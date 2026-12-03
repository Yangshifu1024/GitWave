package workbench

import (
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestNativeSubmoduleInitUpdateAndDeactivate(t *testing.T) {
	parent, git := historyRepository(t)
	source, sourceGit := historyRepository(t)
	git("", "commit", "--allow-empty", "-m", "Superproject base")
	sourceGit("", "commit", "--allow-empty", "-m", "Submodule commit")
	git("", "-c", "protocol.file.allow=always", "submodule", "add", "--name", "library", "--", source, "deps/library")
	git("", "commit", "-m", "Register library")
	repo, cloneGit := historyRepository(t)
	cloneGit("", "fetch", "--", parent, "main")
	cloneGit("", "reset", "--hard", "FETCH_HEAD")

	app := refTestApp(t, repo)
	const timeout = 12 * time.Second
	app.WaitUntil(timeout, func() bool { return len(app.QueryMounted("id:submodule-open-add")) == 1 })
	if app.Exists("id:submodule-row") {
		t.Fatal("submodules should start collapsed")
	}
	app.Press("id:submodules-toggle")
	app.WaitFor("id:submodule-row", timeout)
	app.WaitFor("id:submodule-init", timeout)
	app.Press("id:submodule-init")
	app.WaitFor("id:submodule-update", timeout)
	app.Press("id:submodule-update")
	app.WaitFor("text:Updated submodule \"library\"", timeout)
	checkout := filepath.Join(repo, "deps", "library")
	marker := filepath.Join(checkout, "local.txt")
	if err := os.WriteFile(marker, []byte("local content"), 0o600); err != nil {
		t.Fatal(err)
	}
	app.Press("id:submodule-deinit")
	app.WaitFor("id:submodule-dialog", timeout)
	app.Press("label:Cancel")
	app.WaitForGone("id:submodule-dialog", timeout)
	app.WaitFor("id:submodule-deinit", timeout)
	app.Press("id:submodule-deinit")
	app.WaitFor("id:submodule-dialog", timeout)
	app.Press("id:submodule-confirm")
	app.WaitFor("id:submodule-init", timeout)
	if got, err := os.ReadFile(marker); err != nil || string(got) != "local content" {
		t.Fatalf("deactivation lost untracked content: %q, %v", got, err)
	}
}

func TestNativeSubmoduleAddStagesSelectedPath(t *testing.T) {
	repo, git := historyRepository(t)
	source, sourceGit := historyRepository(t)
	git("", "commit", "--allow-empty", "-m", "Superproject base")
	sourceGit("", "commit", "--allow-empty", "-m", "Library commit")
	head := git("", "rev-parse", "HEAD")

	app := refTestApp(t, repo)
	const timeout = 12 * time.Second
	const firstAdd = "id:submodules-header >> id:submodule-open-add"
	app.WaitUntil(timeout, func() bool {
		return len(app.QueryMounted(firstAdd)) == 1 && !app.FindMounted(firstAdd).Props.Disabled
	})
	if app.FindMounted(firstAdd).Style.Opacity != 0 {
		t.Fatal("add button should be hidden until the submodule header is hovered")
	}
	app.Hover("id:submodules-toggle")
	app.WaitUntil(timeout, func() bool { return app.FindMounted(firstAdd).Style.Opacity == 1 })
	app.Hover(firstAdd)
	app.HoverOut()
	app.WaitUntil(timeout, func() bool { return app.FindMounted(firstAdd).Style.Opacity == 0 })
	app.Hover("id:submodules-toggle")
	app.Press(firstAdd)
	app.WaitFor("id:submodule-add-form", timeout)
	app.Type("id:submodule-url", source)
	app.Type("id:submodule-path", "deps/module")
	app.Press("id:submodule-add")
	app.WaitForGone("id:submodule-add-form", timeout)
	app.Press("id:submodules-toggle")
	app.WaitFor("id:submodule-deinit", timeout)
	if staged := git("", "diff", "--cached", "--name-only"); staged != ".gitmodules\ndeps/module" {
		t.Fatalf("unexpected staged paths: %q", staged)
	}
	if got := git("", "rev-parse", "HEAD"); got != head {
		t.Fatalf("adding a submodule moved the branch: %q", got)
	}
}
