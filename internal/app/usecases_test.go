package app_test

import (
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
	"github.com/Yangshifu1024/GitWave/internal/infra/ai"
)

func TestAppWorkingCopyPartialStageDiscardAndReadFile(t *testing.T) {
	appCtx := setupTestApp(t)
	ctx := context.Background()

	ws, err := appCtx.CreateWorkspace(ctx, "WC Test")
	if err != nil {
		t.Fatal(err)
	}
	repoDir := filepath.Join(t.TempDir(), "repo")
	repo, err := appCtx.InitRepo(ctx, ws.ID, repoDir)
	if err != nil {
		t.Fatal(err)
	}
	runGit(t, repoDir, "config", "user.name", "Test")
	runGit(t, repoDir, "config", "user.email", "test@local")

	var base []string
	for i := range 20 {
		base = append(base, "line-"+string(rune('a'+i)))
	}
	_ = os.WriteFile(filepath.Join(repoDir, "notes.txt"), []byte(strings.Join(base, "\n")+"\n"), 0o644)
	if err := appCtx.StageFiles(ctx, ws.ID, repo.ID, []string{"notes.txt"}); err != nil {
		t.Fatalf("StageFiles: %v", err)
	}
	if _, err := appCtx.Commit(ctx, ws.ID, repo.ID, "base"); err != nil {
		t.Fatalf("Commit: %v", err)
	}

	// Edit two separated hunks
	edited := append([]string(nil), base...)
	edited[1] = "line-b-staged"
	edited[18] = "line-s-discarded"
	_ = os.WriteFile(filepath.Join(repoDir, "notes.txt"), []byte(strings.Join(edited, "\n")+"\n"), 0o644)

	prev, err := appCtx.PreviewPartial(ctx, ws.ID, repo.ID, "notes.txt", false)
	if err != nil || len(prev.Hunks) != 2 {
		t.Fatalf("PreviewPartial = (%+v, %v), want 2 hunks", prev, err)
	}

	// Stage hunk 0, discard remaining hunk in worktree
	if err := appCtx.ApplyPartial(ctx, ws.ID, repo.ID, "notes.txt", false, patch.Selection{
		Token: prev.Token,
		Hunk:  0,
	}); err != nil {
		t.Fatalf("ApplyPartial: %v", err)
	}

	prev2, err := appCtx.PreviewPartial(ctx, ws.ID, repo.ID, "notes.txt", false)
	if err != nil || len(prev2.Hunks) != 1 {
		t.Fatalf("PreviewPartial after stage = (%+v, %v), want 1 hunk", prev2, err)
	}
	if err := appCtx.DiscardPartial(ctx, ws.ID, repo.ID, "notes.txt", patch.Selection{
		Token: prev2.Token,
		Hunk:  0,
	}); err != nil {
		t.Fatalf("DiscardPartial: %v", err)
	}

	content, err := appCtx.ReadWorktreeTextFile(ctx, ws.ID, repo.ID, "notes.txt")
	if err != nil {
		t.Fatalf("ReadWorktreeTextFile: %v", err)
	}
	if !strings.Contains(content, "line-b-staged") || strings.Contains(content, "line-s-discarded") {
		t.Fatalf("unexpected notes.txt after partial stage+discard:\n%s", content)
	}

	// Path traversal blocked
	_, err = appCtx.ReadWorktreeTextFile(ctx, ws.ID, repo.ID, "../secret.txt")
	assertAppErrCode(t, err, errcodes.GitPathEscapesWorktree)

	// Gitignore & hooks roundtrip
	if err := appCtx.WriteGitignore(ctx, ws.ID, repo.ID, "*.tmp\n"); err != nil {
		t.Fatalf("WriteGitignore: %v", err)
	}
	if gi, err := appCtx.ReadGitignore(ctx, ws.ID, repo.ID); err != nil || gi != "*.tmp\n" {
		t.Fatalf("ReadGitignore = (%q, %v)", gi, err)
	}
	if err := appCtx.WriteHook(ctx, ws.ID, repo.ID, "pre-commit", "#!/bin/sh\nexit 0\n"); err != nil {
		t.Fatalf("WriteHook: %v", err)
	}
	if body, err := appCtx.ReadHook(ctx, ws.ID, repo.ID, "pre-commit"); err != nil || !strings.Contains(body, "exit 0") {
		t.Fatalf("ReadHook = (%q, %v)", body, err)
	}
}

func TestAppBranchesHistoryMergeConflictAndRebase(t *testing.T) {
	// Close the app and its cat-file processes before TempDir removes their working directory.
	repoDir := filepath.Join(t.TempDir(), "repo")
	appCtx := setupTestApp(t)
	ctx := context.Background()

	ws, err := appCtx.CreateWorkspace(ctx, "Refs WS")
	if err != nil {
		t.Fatal(err)
	}
	repo, err := appCtx.InitRepo(ctx, ws.ID, repoDir)
	if err != nil {
		t.Fatal(err)
	}
	runGit(t, repoDir, "config", "user.name", "Test")
	runGit(t, repoDir, "config", "user.email", "test@local")

	_ = os.WriteFile(filepath.Join(repoDir, "shared.txt"), []byte("base\n"), 0o644)
	_ = appCtx.StageAll(ctx, ws.ID, repo.ID)
	baseSHA, err := appCtx.Commit(ctx, ws.ID, repo.ID, "base commit")
	if err != nil {
		t.Fatal(err)
	}

	// Push base branch to bare remote so PushedOIDsInTodos has real tracking refs
	bareDir := filepath.Join(t.TempDir(), "origin.git")
	runGit(t, filepath.Dir(bareDir), "init", "--bare", bareDir)
	_ = appCtx.AddRemote(ctx, ws.ID, repo.ID, "origin", bareDir)
	mainBranch := "main"
	if branches, bErr := appCtx.ListBranches(ctx, ws.ID, repo.ID); bErr == nil {
		for _, b := range branches {
			if b.IsCurrent {
				mainBranch = b.Name
				break
			}
		}
	}
	runGit(t, repoDir, "push", "-u", "origin", mainBranch)

	// Create feature branch with conflicting change
	if err := appCtx.CreateBranch(ctx, ws.ID, repo.ID, "feature/conflict", baseSHA, false); err != nil {
		t.Fatalf("CreateBranch: %v", err)
	}
	if err := appCtx.CheckoutBranch(ctx, ws.ID, repo.ID, "feature/conflict", false); err != nil {
		t.Fatalf("CheckoutBranch feature: %v", err)
	}
	_ = os.WriteFile(filepath.Join(repoDir, "shared.txt"), []byte("feature side\n"), 0o644)
	_ = appCtx.StageAll(ctx, ws.ID, repo.ID)
	if _, err := appCtx.Commit(ctx, ws.ID, repo.ID, "feature edit"); err != nil {
		t.Fatal(err)
	}

	// Diverge main branch and push first commit, keep second local
	if err := appCtx.CheckoutBranch(ctx, ws.ID, repo.ID, mainBranch, false); err != nil {
		t.Fatal(err)
	}
	_ = os.WriteFile(filepath.Join(repoDir, "shared.txt"), []byte("main side\n"), 0o644)
	_ = appCtx.StageAll(ctx, ws.ID, repo.ID)
	cPushed, err := appCtx.Commit(ctx, ws.ID, repo.ID, "main edit")
	if err != nil {
		t.Fatal(err)
	}
	runGit(t, repoDir, "push", "origin", mainBranch)

	_ = os.WriteFile(filepath.Join(repoDir, "extra.txt"), []byte("local only\n"), 0o644)
	_ = appCtx.StageAll(ctx, ws.ID, repo.ID)
	_, err = appCtx.Commit(ctx, ws.ID, repo.ID, "local unpushed")
	if err != nil {
		t.Fatal(err)
	}

	// Verify history page + commit details + pushed OID detection
	page, err := appCtx.GetCommitPage(ctx, ws.ID, repo.ID, gitcli.HistoryPageOptions{Limit: 10})
	if err != nil || len(page.Commits) < 3 {
		t.Fatalf("GetCommitPage = (%+v, %v)", page, err)
	}
	det, err := appCtx.GetCommitDetails(ctx, ws.ID, repo.ID, cPushed)
	if err != nil || det.SHA != cPushed {
		t.Fatalf("GetCommitDetails = (%+v, %v)", det, err)
	}

	todos, err := appCtx.PlanInteractiveRebase(ctx, ws.ID, repo.ID, baseSHA)
	if err != nil || len(todos) != 2 {
		t.Fatalf("PlanInteractiveRebase = (%+v, %v)", todos, err)
	}
	pushed, err := appCtx.PushedOIDsInTodos(ctx, ws.ID, repo.ID, baseSHA, todos)
	if err != nil || len(pushed) != 1 || pushed[0] != cPushed {
		t.Fatalf("PushedOIDsInTodos = (%v, %v), want [%s]", pushed, err, cPushed)
	}

	// Trigger merge conflict -> inspect sides -> resolve -> commit
	mergeRes, err := appCtx.MergeBranch(ctx, ws.ID, repo.ID, "feature/conflict", false)
	if err != nil || mergeRes.Kind != gitcli.MergeKindConflicts {
		t.Fatalf("expected MergeKindConflicts, got (%+v, %v)", mergeRes, err)
	}
	conflicts, err := appCtx.ListConflicts(ctx, ws.ID, repo.ID)
	if err != nil || len(conflicts) != 1 || conflicts[0].Path != "shared.txt" {
		t.Fatalf("ListConflicts = (%+v, %v)", conflicts, err)
	}
	sides, err := appCtx.GetConflictSides(ctx, ws.ID, repo.ID, "shared.txt")
	if err != nil || sides.Ours == nil || sides.Theirs == nil {
		t.Fatalf("GetConflictSides = (%+v, %v)", sides, err)
	}
	if err := appCtx.ResolveConflict(ctx, ws.ID, repo.ID, "shared.txt", "resolved both\n"); err != nil {
		t.Fatalf("ResolveConflict: %v", err)
	}
	if remaining, err := appCtx.ListConflicts(ctx, ws.ID, repo.ID); err != nil || len(remaining) != 0 {
		t.Fatalf("expected 0 remaining conflicts, got (%+v, %v)", remaining, err)
	}
}

func TestAppAIPreviewRescrubsEditedPromptAndDetectsPrivateKey(t *testing.T) {
	appCtx := setupTestApp(t)
	ctx := context.Background()

	var capturedBody string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		capturedBody = string(body)
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(map[string]any{
			"choices": []map[string]any{
				{"message": map[string]string{"content": "ok explanation"}},
			},
		})
	}))
	defer srv.Close()

	provider := "openai"
	model := "gpt-test"
	baseURL := srv.URL
	if _, err := appCtx.SaveGlobalAISettings(ctx, nil, app.GlobalAISettings{
		Provider: &provider,
		Model:    &model,
		BaseURL:  &baseURL,
	}); err != nil {
		t.Fatalf("SaveGlobalAISettings: %v", err)
	}
	if err := ai.SetAPIKey(appCtx.Secrets, provider, "sk-test-key-123"); err != nil {
		t.Fatalf("SetAPIKey: %v", err)
	}

	ws, err := appCtx.CreateWorkspace(ctx, "AI WS")
	if err != nil {
		t.Fatal(err)
	}
	repoDir := filepath.Join(t.TempDir(), "repo")
	repo, err := appCtx.InitRepo(ctx, ws.ID, repoDir)
	if err != nil {
		t.Fatal(err)
	}

	pemSnippet := "-----BEGIN PRIVATE KEY-----\nABC\n-----END PRIVATE KEY-----"
	prev, err := appCtx.BuildDiffExplainPreview(ctx, ws.ID, repo.ID, pemSnippet)
	if err != nil {
		t.Fatalf("BuildDiffExplainPreview: %v", err)
	}
	if !prev.PrivateKeyWarning {
		t.Fatal("expected PrivateKeyWarning=true when diff contains PEM header")
	}

	edited := "Explain safely\nAPI_TOKEN=ghp_supersecret123456\n"
	res, err := appCtx.ConfirmAndSendPreview(ctx, ws.ID, repo.ID, prev.PreviewID, &edited, nil)
	if err != nil {
		t.Fatalf("ConfirmAndSendPreview: %v", err)
	}
	if res.Content != "ok explanation" {
		t.Fatalf("AI response = %q, want ok explanation", res.Content)
	}
	if strings.Contains(capturedBody, "ghp_supersecret123456") {
		t.Fatalf("ConfirmAndSendPreview leaked unredacted token from edited prompt: %s", capturedBody)
	}
}
