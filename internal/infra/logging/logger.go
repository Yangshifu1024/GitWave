package logging

import (
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"strings"

	"gopkg.in/natefinch/lumberjack.v2"
)

// Init configures a structured JSON slog.Logger writing to <baseDir>/logs/gitwave.log
// with size/age rotation. Honors GITWAVE_LOG=debug.
func Init(baseDir string, debug bool) (*slog.Logger, io.Closer, error) {
	logsDir := filepath.Join(baseDir, "logs")
	if err := os.MkdirAll(logsDir, 0o755); err != nil {
		return nil, nil, err
	}

	if strings.EqualFold(strings.TrimSpace(os.Getenv("GITWAVE_LOG")), "debug") {
		debug = true
	}

	level := slog.LevelInfo
	if debug {
		level = slog.LevelDebug
	}

	rotator := &lumberjack.Logger{
		Filename:   filepath.Join(logsDir, "gitwave.log"),
		MaxSize:    10,
		MaxBackups: 5,
		MaxAge:     14,
		Compress:   false,
	}

	handler := slog.NewJSONHandler(rotator, &slog.HandlerOptions{Level: level})
	logger := slog.New(handler)
	return logger, rotator, nil
}
