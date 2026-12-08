package main

import (
	"fmt"
	"os"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/askpass"
	"github.com/Yangshifu1024/GitWave/internal/infra/logging"
	"github.com/Yangshifu1024/GitWave/internal/storage"
	"github.com/Yangshifu1024/GitWave/internal/ui"
)

func main() {
	// Dispatch self-invoked internal subprocess modes (GIT_ASKPASS / GIT_SEQUENCE_EDITOR)
	// before initializing SQLite or opening any native GUI window.
	var subArgs []string
	if len(os.Args) > 1 {
		subArgs = os.Args[1:]
	}
	if handled, code := askpass.DispatchInternalMode(subArgs); handled {
		os.Exit(code)
	}

	stateDir, err := storage.StateDir()
	if err != nil {
		fmt.Fprintf(os.Stderr, "gitwave: resolve state dir: %v\n", err)
		os.Exit(1)
	}

	logger, logCloser, logErr := logging.Init(stateDir, false)
	if logErr != nil {
		fmt.Fprintf(os.Stderr, "gitwave: init logger: %v\n", logErr)
	}

	db, err := storage.Open()
	if err != nil {
		fmt.Fprintf(os.Stderr, "gitwave: open sqlite state: %v\n", err)
		os.Exit(1)
	}
	defer db.Close()

	appCtx, err := app.NewAppContext(app.Options{
		Workspaces: storage.NewSQLiteWorkspaceRepo(db),
		Settings:   storage.NewSQLiteAppSettingsRepo(db),
		Logger:     logger,
		LogCloser:  logCloser,
	})
	if err != nil {
		fmt.Fprintf(os.Stderr, "gitwave: init app context: %v\n", err)
		os.Exit(1)
	}
	defer appCtx.Close()

	if err := ui.Run(appCtx); err != nil {
		fmt.Fprintf(os.Stderr, "gitwave: ui exit: %v\n", err)
		os.Exit(1)
	}
}
