package app

import (
	"context"
	"encoding/json"
	"fmt"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/infra/ai"
)

const (
	defaultPreviewTTL    = 10 * time.Minute
	maxStoredPreviews    = 64
	maxAIPromptDiffChars = 64 * 1024
)

// AIPreviewPayload is returned to the UI before sending any text to an AI provider.
type AIPreviewPayload struct {
	PreviewID         uint64             `json:"preview_id"`
	Kind              string             `json:"kind"`
	System            string             `json:"system"`
	User              string             `json:"user"`
	Counts            ai.RedactionCounts `json:"counts"`
	PrivateKeyWarning bool               `json:"private_key_warning"`
	ExpiresAt         time.Time          `json:"expires_at"`
}

type storedPreview struct {
	id          uint64
	workspaceID string
	repoID      string
	prompt      ai.PreparedPrompt
	expiresAt   time.Time
}

// PreviewStore holds pending scrubbed AI previews awaiting explicit user confirmation.
type PreviewStore struct {
	mu      sync.Mutex
	ttl     time.Duration
	nextID  atomic.Uint64
	entries map[uint64]storedPreview
	order   []uint64
}

func newPreviewStore() *PreviewStore {
	return &PreviewStore{
		ttl:     defaultPreviewTTL,
		entries: make(map[uint64]storedPreview),
	}
}

// SetPreviewTTL overrides preview expiration duration (primarily for testing).
func (a *AppContext) SetPreviewTTL(ttl time.Duration) {
	a.aiPreviews.mu.Lock()
	a.aiPreviews.ttl = ttl
	a.aiPreviews.mu.Unlock()
}

func (s *PreviewStore) put(workspaceID, repoID string, prompt ai.PreparedPrompt) (uint64, time.Time) {
	s.mu.Lock()
	defer s.mu.Unlock()

	now := time.Now()
	// Evict expired entries first.
	for id, e := range s.entries {
		if now.After(e.expiresAt) {
			delete(s.entries, id)
		}
	}
	// Trim oldest if at capacity.
	for len(s.entries) >= maxStoredPreviews && len(s.order) > 0 {
		oldest := s.order[0]
		s.order = s.order[1:]
		delete(s.entries, oldest)
	}

	id := s.nextID.Add(1)
	exp := now.Add(s.ttl)
	s.entries[id] = storedPreview{
		id:          id,
		workspaceID: workspaceID,
		repoID:      repoID,
		prompt:      prompt,
		expiresAt:   exp,
	}
	s.order = append(s.order, id)
	return id, exp
}

func (s *PreviewStore) take(workspaceID, repoID string, id uint64) (storedPreview, error) {
	s.mu.Lock()
	defer s.mu.Unlock()

	entry, ok := s.entries[id]
	if !ok {
		return storedPreview{}, domain.NewProtocolError(
			errcodes.UsecaseAIPreviewExpired,
			"AI preview has expired or been discarded. Regenerate the preview before sending.",
		)
	}
	delete(s.entries, id)
	if entry.workspaceID != workspaceID || entry.repoID != repoID || time.Now().After(entry.expiresAt) {
		return storedPreview{}, domain.NewProtocolError(
			errcodes.UsecaseAIPreviewExpired,
			"AI preview has expired. Regenerate the preview before sending.",
		)
	}
	return entry, nil
}

func (s *PreviewStore) discard(id uint64) {
	s.mu.Lock()
	delete(s.entries, id)
	s.mu.Unlock()
}

// BuildCommitPreview collects staged diffs, applies scrubbing, and caches a preview for confirmation.
func (a *AppContext) BuildCommitPreview(ctx context.Context, workspaceID, repoID string) (AIPreviewPayload, error) {
	ws, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	summary, err := a.Git.DiffIndexToHead(ctx, repo.Path)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	if len(summary.Files) == 0 {
		return AIPreviewPayload{}, domain.NewProtocolError(
			errcodes.UsecaseCommitNoStaged,
			"no staged changes to generate commit message",
		)
	}

	eff := effectiveWorkspaceSettings(ws, repo)
	rules := ai.LoadRepoRules(repo.Path)
	_, _, replyLang, _ := a.resolveProviderChain(ctx, workspaceID, repoID)

	baseSystem := "You are an assistant helping write a clear, concise Git commit message from staged diffs."
	if eff.CommitConvention != nil && strings.TrimSpace(*eff.CommitConvention) != "" {
		baseSystem += " Follow convention: " + strings.TrimSpace(*eff.CommitConvention)
	}
	sys := assembleSystemPrompt(baseSystem, rules, eff.PromptTemplates.Commit, replyLang)
	diffText := formatFileDiffsForPrompt(summary.Files, maxAIPromptDiffChars)
	return a.storePreview("commit", workspaceID, repoID, sys, "Staged diff:\n"+diffText), nil
}

// BuildPRPreview builds a scrubbed preview for PR title/description from `base..head`.
func (a *AppContext) BuildPRPreview(ctx context.Context, workspaceID, repoID, baseBranch, headBranch string) (AIPreviewPayload, error) {
	ws, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	commits, err := a.Git.CommitsAheadOf(ctx, repo.Path, baseBranch, headBranch)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	if len(commits) == 0 {
		return AIPreviewPayload{}, domain.NewProtocolError(
			errcodes.UsecasePRNoCommitsAhead,
			"no commits ahead of base branch to generate PR description",
		)
	}

	eff := effectiveWorkspaceSettings(ws, repo)
	rules := ai.LoadRepoRules(repo.Path)
	_, _, replyLang, _ := a.resolveProviderChain(ctx, workspaceID, repoID)

	sys := assembleSystemPrompt(
		"You are an assistant drafting a clear pull request summary and test plan from commit history.",
		rules,
		eff.PromptTemplates.PR,
		replyLang,
	)
	user := fmt.Sprintf("Base: %s\nHead: %s\n\nCommits:\n%s", baseBranch, headBranch, formatPRCommitsForPrompt(commits))
	return a.storePreview("pr", workspaceID, repoID, sys, user), nil
}

// BuildDiffExplainPreview builds a scrubbed preview explaining a file or commit diff.
func (a *AppContext) BuildDiffExplainPreview(ctx context.Context, workspaceID, repoID, diffText string) (AIPreviewPayload, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	rules := ai.LoadRepoRules(repoPath)
	_, _, replyLang, _ := a.resolveProviderChain(ctx, workspaceID, repoID)

	sys := assembleSystemPrompt("Explain the following Git diff clearly and concisely.", rules, nil, replyLang)
	return a.storePreview("diff_explain", workspaceID, repoID, sys, diffText), nil
}

// BuildCommitExplainPreview builds a scrubbed preview explaining a specific commit.
func (a *AppContext) BuildCommitExplainPreview(ctx context.Context, workspaceID, repoID, sha string) (AIPreviewPayload, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	details, err := a.Git.CommitDetails(ctx, repoPath, sha)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	diffSummary, err := a.Git.DiffCommitVsParent(ctx, repoPath, sha)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	rules := ai.LoadRepoRules(repoPath)
	_, _, replyLang, _ := a.resolveProviderChain(ctx, workspaceID, repoID)

	sys := assembleSystemPrompt(
		"Explain this Git commit clearly: summarize intent, key changes, and potential risks.",
		rules,
		nil,
		replyLang,
	)
	diffText := formatFileDiffsForPrompt(diffSummary.Files, maxAIPromptDiffChars)
	user := fmt.Sprintf("Commit: %s\nAuthor: %s\nMessage:\n%s\n\nDiff:\n%s",
		details.SHA, details.Author, details.MessageFull, diffText)
	return a.storePreview("commit_explain", workspaceID, repoID, sys, user), nil
}

// PaletteIntent represents a structured command-palette action suggested by AI.
type PaletteIntent struct {
	Action          string            `json:"action"`
	Params          map[string]string `json:"params,omitempty"`
	Summary         string            `json:"summary"`
	RequiresConfirm bool              `json:"requires_confirm"`
}

// BuildPaletteIntentPreview builds a scrubbed preview translating natural language into a GitWave palette intent.
func (a *AppContext) BuildPaletteIntentPreview(ctx context.Context, workspaceID, repoID, query string) (AIPreviewPayload, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	branches, _ := a.Git.ListBranches(ctx, repoPath)
	wc, _ := a.Git.Status(ctx, repoPath, repoID)
	page, _ := a.Git.CommitLogPage(ctx, repoPath, gitcli.HistoryPageOptions{Limit: 12})

	var activeBranch string
	var branchNames []string
	for _, b := range branches {
		if b.IsCurrent {
			activeBranch = b.Name
		}
		if b.Kind == domain.BranchKindLocal {
			branchNames = append(branchNames, b.Name)
		}
	}
	var recentCommits strings.Builder
	for _, c := range page.Commits {
		short := c.SHA
		if len(short) > 8 {
			short = short[:8]
		}
		fmt.Fprintf(&recentCommits, "- %s %s\n", short, c.MessageSummary)
	}

	var stagedCount, unstagedCount int
	for _, f := range wc.Files {
		if f.Staged {
			stagedCount++
		} else {
			unstagedCount++
		}
	}

	rules := ai.LoadRepoRules(repoPath)
	_, _, replyLang, _ := a.resolveProviderChain(ctx, workspaceID, repoID)

	baseSys := `Convert the user's request into a single JSON object matching this schema:
{"action":"create_branch|checkout_branch|create_tag|stash_changes|fetch_remotes|locate_commit|explain_commit|none","params":{"name":"...","from":"...","sha":"...","message":"..."},"summary":"short description","requires_confirm":true}
Respond ONLY with valid JSON.`
	sys := assembleSystemPrompt(baseSys, rules, nil, replyLang)
	user := fmt.Sprintf("Active branch: %s\nLocal branches: %s\nWorking copy changes: %d unstaged, %d staged\nRecent commits:\n%s\nUser request: %s",
		activeBranch, strings.Join(branchNames, ", "), unstagedCount, stagedCount, recentCommits.String(), strings.TrimSpace(query))
	return a.storePreview("palette_intent", workspaceID, repoID, sys, user), nil
}

// ParsePaletteIntent extracts a PaletteIntent JSON object from a raw LLM response (including fenced JSON).
func ParsePaletteIntent(raw string) (PaletteIntent, error) {
	text := strings.TrimSpace(raw)
	if start := strings.Index(text, "{"); start >= 0 {
		if end := strings.LastIndex(text, "}"); end > start {
			text = text[start : end+1]
		}
	}
	var intent PaletteIntent
	if err := json.Unmarshal([]byte(text), &intent); err != nil {
		return PaletteIntent{}, err
	}
	intent.Action = strings.TrimSpace(intent.Action)
	if intent.Action == "" {
		intent.Action = "none"
	}
	return intent, nil
}

// BuildConflictExplainPreview builds a scrubbed preview explaining a 3-way conflict.
func (a *AppContext) BuildConflictExplainPreview(ctx context.Context, workspaceID, repoID, relPath string) (AIPreviewPayload, error) {
	ws, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	sides, err := a.Git.GetConflictSides(ctx, repo.Path, relPath)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	eff := effectiveWorkspaceSettings(ws, repo)
	rules := ai.LoadRepoRules(repo.Path)
	_, _, replyLang, _ := a.resolveProviderChain(ctx, workspaceID, repoID)

	sys := assembleSystemPrompt(
		"Explain this 3-way merge conflict and suggest how to combine both sides safely.",
		rules,
		eff.PromptTemplates.Conflict,
		replyLang,
	)
	deref := func(p *string) string {
		if p == nil {
			return "<absent>"
		}
		return *p
	}
	user := fmt.Sprintf("File: %s\n\n=== BASE ===\n%s\n\n=== OURS ===\n%s\n\n=== THEIRS ===\n%s\n",
		relPath, deref(sides.Base), deref(sides.Ours), deref(sides.Theirs))
	return a.storePreview("conflict_explain", workspaceID, repoID, sys, user), nil
}

// BuildHealthSummaryPreview builds a scrubbed preview summarizing repository health.
func (a *AppContext) BuildHealthSummaryPreview(ctx context.Context, workspaceID, repoID string, staleDays int) (AIPreviewPayload, error) {
	ws, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	report, err := a.Git.CollectHealth(ctx, repo.Path, staleDays)
	if err != nil {
		return AIPreviewPayload{}, err
	}
	eff := effectiveWorkspaceSettings(ws, repo)
	rules := ai.LoadRepoRules(repo.Path)
	_, _, replyLang, _ := a.resolveProviderChain(ctx, workspaceID, repoID)

	sys := assembleSystemPrompt(
		"Summarize repository health metrics and actionable cleanup recommendations.",
		rules,
		eff.PromptTemplates.Health,
		replyLang,
	)
	return a.storePreview("health", workspaceID, repoID, sys, formatHealthReportForPrompt(report)), nil
}

func (a *AppContext) storePreview(kind, workspaceID, repoID, systemPrompt, rawUserPrompt string) AIPreviewPayload {
	pkWarn := ai.ContainsPrivateKey([]byte(rawUserPrompt))
	prepared := ai.NewPreparedPrompt(systemPrompt, rawUserPrompt)
	id, exp := a.aiPreviews.put(workspaceID, repoID, prepared)
	return AIPreviewPayload{
		PreviewID:         id,
		Kind:              kind,
		System:            prepared.System,
		User:              prepared.User,
		Counts:            prepared.Counts,
		PrivateKeyWarning: pkWarn,
		ExpiresAt:         exp,
	}
}

// ConfirmAndSendPreview sends a previously built preview (with optional user edits re-scrubbed) to AI.
func (a *AppContext) ConfirmAndSendPreview(
	ctx context.Context,
	workspaceID, repoID string,
	previewID uint64,
	editedUserPrompt *string,
	onDelta func(string),
) (ai.CompletionResult, error) {
	entry, err := a.aiPreviews.take(workspaceID, repoID, previewID)
	if err != nil {
		return ai.CompletionResult{}, err
	}

	prompt := entry.prompt
	if editedUserPrompt != nil {
		// Re-scrub user edits so secrets manually pasted into the preview cannot leak unredacted.
		prompt = ai.NewPreparedPrompt(entry.prompt.System, *editedUserPrompt)
	}

	chain, offline, _, err := a.resolveProviderChain(ctx, workspaceID, repoID)
	if err != nil {
		return ai.CompletionResult{}, err
	}

	if onDelta != nil {
		return a.AI.Stream(ctx, chain, offline, prompt, onDelta)
	}
	return a.AI.Complete(ctx, chain, offline, prompt)
}

// DiscardPreview immediately deletes an unconfirmed preview from memory.
func (a *AppContext) DiscardPreview(previewID uint64) {
	a.aiPreviews.discard(previewID)
}
