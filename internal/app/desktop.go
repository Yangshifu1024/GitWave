package app

import (
	"github.com/Yangshifu1024/GitWave/internal/infra/exttools"
	"github.com/Yangshifu1024/GitWave/internal/infra/sysmon"
	"time"
)

func (a *AppContext) WatchRepository(path string, changed func()) (uint64, error) {
	if a.watcher == nil {
		return 0, nil
	}
	return a.watcher.WatchWithGeneration(path, changed)
}

func (a *AppContext) StopRepositoryWatch() {
	if a.watcher != nil {
		a.watcher.Stop()
	}
}

func (a *AppContext) StopRepositoryWatchIfCurrent(gen uint64) {
	if a.watcher != nil {
		a.watcher.StopIfGeneration(gen)
	}
}

func (a *AppContext) HasExternalTools() bool               { return a.extTools != nil }
func (a *AppContext) DetectTerminals() []exttools.ToolInfo { return a.extTools.DetectTerminals() }
func (a *AppContext) DetectEditors() []exttools.ToolInfo   { return a.extTools.DetectEditors() }
func (a *AppContext) OpenInTerminal(id, path string) error {
	return a.extTools.OpenInTerminal(id, path)
}
func (a *AppContext) OpenInEditor(id, path string) error  { return a.extTools.OpenInEditor(id, path) }
func (a *AppContext) OpenInFileManager(path string) error { return a.extTools.OpenInFileManager(path) }
func (a *AppContext) OpenURL(url string) error            { return a.extTools.OpenURL(url) }

func (a *AppContext) MonitorResources(interval time.Duration, receive func(sysmon.Snapshot)) {
	if a.sysmon != nil {
		a.sysmon.Start(interval, receive)
	}
}
