package app_test

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/infra/keychain"
	"github.com/Yangshifu1024/GitWave/internal/storage"
)

func setupTestApp(t *testing.T) *app.AppContext {
	t.Helper()
	db, err := storage.OpenInMemory()
	if err != nil {
		t.Fatalf("OpenInMemory: %v", err)
	}
	t.Cleanup(func() { _ = db.Close() })

	ctx, err := app.NewAppContext(app.Options{
		Workspaces: storage.NewSQLiteWorkspaceRepo(db),
		Settings:   storage.NewSQLiteAppSettingsRepo(db),
		Secrets:    keychain.NewMemoryStore(),
	})
	if err != nil {
		t.Fatalf("NewAppContext: %v", err)
	}
	t.Cleanup(func() { _ = ctx.Close() })
	return ctx
}

func runGit(t *testing.T, dir string, args ...string) {
	t.Helper()
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git %v failed: %v\n%s", args, err, out)
	}
}

func assertAppErrCode(t *testing.T, err error, code string) {
	t.Helper()
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || appErr.Code != code {
		t.Fatalf("expected error code %q, got %v", code, err)
	}
}

func TestAppWorkspaceCatalogRepoAndTransferLifecycle(t *testing.T) {
	appCtx := setupTestApp(t)
	ctx := context.Background()

	// Empty name rejected
	_, err := appCtx.CreateWorkspace(ctx, "   ")
	assertAppErrCode(t, err, errcodes.UsecaseWorkspaceNameEmpty)

	ws, err := appCtx.CreateWorkspace(ctx, "Core Work")
	if err != nil {
		t.Fatalf("CreateWorkspace: %v", err)
	}

	// InitRepo + deduplicated AddLocalRepos
	repoDir := filepath.Join(t.TempDir(), "myrepo")
	r1, err := appCtx.InitRepo(ctx, ws.ID, repoDir)
	if err != nil {
		t.Fatalf("InitRepo: %v", err)
	}
	runGit(t, repoDir, "config", "user.name", "Test")
	runGit(t, repoDir, "config", "user.email", "test@local")

	dups, err := appCtx.AddLocalRepos(ctx, ws.ID, []string{repoDir})
	if err != nil || len(dups) != 0 {
		t.Fatalf("expected 0 duplicate repos added, got %+v err=%v", dups, err)
	}

	// Dirty repo detection & commit
	_ = os.WriteFile(filepath.Join(repoDir, "a.txt"), []byte("hello\n"), 0o644)
	dirty, err := appCtx.GetDirtyRepos(ctx, ws.ID)
	if err != nil || len(dirty) != 1 || dirty[0] != r1.ID {
		t.Fatalf("GetDirtyRepos: %v err=%v", dirty, err)
	}
	if err := appCtx.StageAll(ctx, ws.ID, r1.ID); err != nil {
		t.Fatalf("StageAll: %v", err)
	}
	if _, err := appCtx.Commit(ctx, ws.ID, r1.ID, "init"); err != nil {
		t.Fatalf("Commit: %v", err)
	}
	dirty, _ = appCtx.GetDirtyRepos(ctx, ws.ID)
	if len(dirty) != 0 {
		t.Fatalf("expected 0 dirty repos after commit, got %v", dirty)
	}

	// Export and import workspace
	exportPath := filepath.Join(t.TempDir(), storage.WorkspaceTransferFilename(ws.Name))
	if err := appCtx.ExportWorkspaceFile(ctx, ws.ID, exportPath); err != nil {
		t.Fatalf("ExportWorkspaceFile: %v", err)
	}
	imported, err := appCtx.ImportWorkspaceFile(ctx, exportPath)
	if err != nil || imported.ID == ws.ID || len(imported.Repos) != 1 {
		t.Fatalf("ImportWorkspaceFile: %+v err=%v", imported, err)
	}

	// Detect missing repo + relink
	goneDir := filepath.Join(t.TempDir(), "gone")
	_ = os.MkdirAll(goneDir, 0o755)
	_ = os.RemoveAll(goneDir)
	_ = appCtx.MarkRepoMissing(ctx, ws.ID, r1.ID)
	if err := appCtx.RelinkRepo(ctx, ws.ID, r1.ID, repoDir); err != nil {
		t.Fatalf("RelinkRepo: %v", err)
	}
}

func TestAppAISettingsCASPreviewScrubbingAndOfflinePolicy(t *testing.T) {
	appCtx := setupTestApp(t)
	ctx := context.Background()

	// Setup mock OpenAI-compatible server
	var receivedBody string
	var serverHits atomic.Int32
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		serverHits.Add(1)
		raw, _ := io.ReadAll(r.Body)
		receivedBody = string(raw)
		_ = json.NewEncoder(w).Encode(map[string]any{
			"choices": []map[string]any{
				{"message": map[string]string{"content": "feat: add scrubbed config"}},
			},
		})
	}))
	defer srv.Close()

	// CAS optimistic locking check
	loaded, err := appCtx.GetGlobalAISettings(ctx)
	if err != nil {
		t.Fatalf("GetGlobalAISettings: %v", err)
	}
	openai := "openai"
	baseURL := srv.URL
	snap1, err := appCtx.SaveGlobalAISettings(ctx, loaded.Snapshot, app.GlobalAISettings{
		Provider: &openai,
		BaseURL:  &baseURL,
	})
	if err != nil {
		t.Fatalf("SaveGlobalAISettings 1: %v", err)
	}
	// Stale snapshot (nil) must conflict with UsecaseAISettingsChanged
	_, err = appCtx.SaveGlobalAISettings(ctx, nil, app.GlobalAISettings{Provider: &openai})
	assertAppErrCode(t, err, errcodes.UsecaseAISettingsChanged)
	_ = snap1

	if err := appCtx.SetProviderAPIKey("openai", "sk-test-key"); err != nil {
		t.Fatalf("SetProviderAPIKey: %v", err)
	}
	statuses, err := appCtx.GetProviderKeyStatuses()
	if err != nil || !statuses["openai"] || statuses["anthropic"] {
		t.Fatalf("GetProviderKeyStatuses: %+v err=%v", statuses, err)
	}

	// Prepare workspace + repo with staged diff containing a secret token
	ws, _ := appCtx.CreateWorkspace(ctx, "AI WS")
	repoDir := filepath.Join(t.TempDir(), "airepo")
	r, err := appCtx.InitRepo(ctx, ws.ID, repoDir)
	if err != nil {
		t.Fatal(err)
	}
	runGit(t, repoDir, "config", "user.name", "Test")
	runGit(t, repoDir, "config", "user.email", "test@local")
	_ = os.WriteFile(filepath.Join(repoDir, "cfg.env"), []byte("GITHUB_TOKEN=ghp_supersecret123456\n"), 0o644)
	_ = appCtx.StageAll(ctx, ws.ID, r.ID)

	// Stage 1: BuildCommitPreview scrubs secret
	prev, err := appCtx.BuildCommitPreview(ctx, ws.ID, r.ID)
	if err != nil {
		t.Fatalf("BuildCommitPreview: %v", err)
	}
	if prev.Counts.SecretLines == 0 || strings.Contains(prev.User, "ghp_supersecret123456") {
		t.Fatalf("secret not scrubbed in preview: %+v", prev)
	}

	// Stage 2: Offline mode blocks cloud AI before HTTP call
	_ = appCtx.SetRepoOffline(ctx, ws.ID, r.ID, true)
	_, err = appCtx.ConfirmAndSendPreview(ctx, ws.ID, r.ID, prev.PreviewID, nil, nil)
	assertAppErrCode(t, err, errcodes.UsecaseAIOfflineMode)
	if serverHits.Load() != 0 {
		t.Fatalf("offline mode must not make HTTP calls, got %d", serverHits.Load())
	}

	// Disable offline mode, build fresh preview, confirm & send
	_ = appCtx.SetRepoOffline(ctx, ws.ID, r.ID, false)
	prev2, _ := appCtx.BuildCommitPreview(ctx, ws.ID, r.ID)
	res, err := appCtx.ConfirmAndSendPreview(ctx, ws.ID, r.ID, prev2.PreviewID, nil, nil)
	if err != nil || res.Content != "feat: add scrubbed config" {
		t.Fatalf("ConfirmAndSendPreview: %+v err=%v", res, err)
	}
	if strings.Contains(receivedBody, "ghp_supersecret123456") {
		t.Fatalf("secret leaked to LLM server: %s", receivedBody)
	}

	// Preview expiration check
	appCtx.SetPreviewTTL(5 * time.Millisecond)
	prev3, _ := appCtx.BuildCommitPreview(ctx, ws.ID, r.ID)
	time.Sleep(15 * time.Millisecond)
	_, err = appCtx.ConfirmAndSendPreview(ctx, ws.ID, r.ID, prev3.PreviewID, nil, nil)
	assertAppErrCode(t, err, errcodes.UsecaseAIPreviewExpired)
}

func TestAppSyncFetchWorkspaceReposAndPreferences(t *testing.T) {
	appCtx := setupTestApp(t)
	ctx := context.Background()

	bareDir := filepath.Join(t.TempDir(), "bare.git")
	runGit(t, filepath.Dir(bareDir), "init", "--bare", "-b", "main", bareDir)

	ws, _ := appCtx.CreateWorkspace(ctx, "Sync WS")
	repoDir := filepath.Join(t.TempDir(), "local")
	r, _ := appCtx.InitRepo(ctx, ws.ID, repoDir)
	runGit(t, repoDir, "symbolic-ref", "HEAD", "refs/heads/main")
	runGit(t, repoDir, "config", "user.name", "Test")
	runGit(t, repoDir, "config", "user.email", "test@local")
	_ = os.WriteFile(filepath.Join(repoDir, "f.txt"), []byte("1\n"), 0o644)
	_ = appCtx.StageAll(ctx, ws.ID, r.ID)
	_, _ = appCtx.Commit(ctx, ws.ID, r.ID, "init")
	_ = appCtx.AddRemote(ctx, ws.ID, r.ID, "origin", bareDir)
	_, err := appCtx.Push(ctx, ws.ID, r.ID, gitcli.PushOptions{Remote: "origin", Branch: "main"})
	if err != nil {
		t.Fatalf("Push: %v", err)
	}

	summary, err := appCtx.FetchWorkspaceRepos(ctx, ws.ID)
	if err != nil || summary.Total != 1 || summary.Succeeded != 1 {
		t.Fatalf("FetchWorkspaceRepos: %+v err=%v", summary, err)
	}

	// Desktop preferences & proxy persistence
	if err := appCtx.SavePreference(ctx, app.StyleKey, "liquid_glass"); err != nil {
		t.Fatalf("SavePreference: %v", err)
	}
	prefs, err := appCtx.GetDesktopPreferences(ctx)
	if err != nil || prefs.Style != "liquid_glass" {
		t.Fatalf("GetDesktopPreferences: %+v err=%v", prefs, err)
	}
	if err := appCtx.SaveProxySettings(ctx, domain.ProxySettings{Mode: domain.ProxyModeOff}); err != nil {
		t.Fatalf("SaveProxySettings: %v", err)
	}
	if !appCtx.Proxy.GitProxyConfig().Clear {
		t.Fatal("expected ProxyModeOff persisted and applied")
	}
}

func TestAppNicknameResetAndAIPaletteExplain(t *testing.T) {
	appCtx := setupTestApp(t)
	ctx := context.Background()

	ws, err := appCtx.CreateWorkspace(ctx, "Feat WS")
	if err != nil {
		t.Fatalf("CreateWorkspace: %v", err)
	}
	repoDir := filepath.Join(t.TempDir(), "repo")
	r, err := appCtx.InitRepo(ctx, ws.ID, repoDir)
	if err != nil {
		t.Fatalf("InitRepo: %v", err)
	}
	runGit(t, repoDir, "config", "user.name", "Test")
	runGit(t, repoDir, "config", "user.email", "test@local")
	_ = os.WriteFile(filepath.Join(repoDir, "a.txt"), []byte("TOKEN=ghp_abc1234567890\n"), 0o644)
	_ = appCtx.StageAll(ctx, ws.ID, r.ID)
	c1, err := appCtx.Commit(ctx, ws.ID, r.ID, "first commit")
	if err != nil {
		t.Fatalf("Commit 1: %v", err)
	}
	_ = os.WriteFile(filepath.Join(repoDir, "a.txt"), []byte("changed\n"), 0o644)
	_ = appCtx.StageAll(ctx, ws.ID, r.ID)
	_, err = appCtx.Commit(ctx, ws.ID, r.ID, "second commit")
	if err != nil {
		t.Fatalf("Commit 2: %v", err)
	}

	nick := "Frontend Core"
	if err := appCtx.UpdateRepoNickname(ctx, ws.ID, r.ID, &nick); err != nil {
		t.Fatalf("UpdateRepoNickname: %v", err)
	}
	loadedWS, _ := appCtx.GetWorkspace(ctx, ws.ID)
	if len(loadedWS.Repos) != 1 || loadedWS.Repos[0].Nickname == nil || *loadedWS.Repos[0].Nickname != "Frontend Core" {
		t.Fatalf("nickname not saved: %+v", loadedWS.Repos)
	}

	// BuildCommitExplainPreview scrubs secrets in commits
	explainPrev, err := appCtx.BuildCommitExplainPreview(ctx, ws.ID, r.ID, c1)
	if err != nil {
		t.Fatalf("BuildCommitExplainPreview: %v", err)
	}
	if strings.Contains(explainPrev.User, "ghp_abc1234567890") {
		t.Fatalf("commit explain preview leaked secret: %s", explainPrev.User)
	}

	// BuildPaletteIntentPreview & ParsePaletteIntent
	palPrev, err := appCtx.BuildPaletteIntentPreview(ctx, ws.ID, r.ID, "switch to feature/ui")
	if err != nil {
		t.Fatalf("BuildPaletteIntentPreview: %v", err)
	}
	if palPrev.Kind != "palette_intent" || !strings.Contains(palPrev.User, "switch to feature/ui") {
		t.Fatalf("unexpected palette preview: %+v", palPrev)
	}
	intent, err := app.ParsePaletteIntent("```json\n{\"action\":\"create_branch\",\"params\":{\"name\":\"feature/ui\"},\"summary\":\"Create branch\",\"requires_confirm\":true}\n```")
	if err != nil || intent.Action != "create_branch" || intent.Params["name"] != "feature/ui" {
		t.Fatalf("ParsePaletteIntent: %+v err=%v", intent, err)
	}

	// Soft reset
	if err := appCtx.ResetCommit(ctx, ws.ID, r.ID, c1, "soft"); err != nil {
		t.Fatalf("ResetCommit soft: %v", err)
	}
}

func TestProbeRepoChangesReusesSnapshotAndMarksFailuresUnknown(t *testing.T) {
	a := setupTestApp(t)
	repos := []domain.RepoRef{
		{ID: "selected", Path: filepath.Join(t.TempDir(), "removed-after-status"), Status: domain.RepoStatusActive},
		{ID: "unreadable", Path: t.TempDir(), Status: domain.RepoStatusActive},
		{ID: "clean", Path: t.TempDir(), Status: domain.RepoStatusActive},
		{ID: "dirty", Path: t.TempDir(), Status: domain.RepoStatusActive},
	}
	runGit(t, repos[2].Path, "init")
	runGit(t, repos[3].Path, "init")
	untracked := filepath.Join(repos[3].Path, "new", "deep")
	if err := os.MkdirAll(untracked, 0755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(untracked, "f"), []byte("new"), 0600); err != nil {
		t.Fatal(err)
	}
	got, err := a.ProbeRepoChanges(context.Background(), repos, "selected", app.ChangesPresent)
	if err == nil || got["selected"] != app.ChangesPresent || got["unreadable"] != app.ChangesUnknown || got["clean"] != app.ChangesClean || got["dirty"] != app.ChangesPresent {
		t.Fatal(got, err)
	}
}
