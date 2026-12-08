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

	profile := storage.ProfileFromEnv()
	logDir, ok := profile.Directory()
	if !ok {
		var err error
		logDir, err = storage.StateDir()
		if err != nil {
			fmt.Fprintf(os.Stderr, "gitwave: resolve state dir: %v\n", err)
			os.Exit(1)
		}
	}

	logger, logCloser, logErr := logging.Init(logDir, false)
	if logErr != nil {
		fmt.Fprintf(os.Stderr, "gitwave: init logger: %v\n", logErr)
	}

	ps, err := storage.OpenProfile(profile)
	if err != nil {
		fmt.Fprintf(os.Stderr, "gitwave: open sqlite state: %v\n", err)
		os.Exit(1)
	}
	defer func() { _ = ps.Close() }()

	appCtx, err := app.NewAppContext(app.Options{
		Workspaces: ps.Repositories,
		Settings:   ps.Settings,
		Logger:     logger,
		LogCloser:  logCloser,
		StateDir:   logDir,
	})
	if err != nil {
		fmt.Fprintf(os.Stderr, "gitwave: init app context: %v\n", err)
		os.Exit(1)
	}
	defer func() { _ = appCtx.Close() }()

	if err := ui.Run(appCtx); err != nil {
		fmt.Fprintf(os.Stderr, "gitwave: ui exit: %v\n", err)
		os.Exit(1)
	}
}
