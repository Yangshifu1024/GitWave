package main

import (
	_ "embed"

	"gitwave.work/internal/workbench"
)

//go:embed nsgo.yaml
var config []byte

//go:embed assets/app-icon.png
var icon []byte

func main() {
	workbench.Run(config, icon)
}
