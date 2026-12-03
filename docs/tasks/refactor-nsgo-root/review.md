# NSGo project root review

The root application embeds the icon and project configuration. The workbench package owns the UI and its tests. Both release packaging and development now resolve the same project directory.

Review found that NSGo v0.3.0 only discovers tests in the current package when a native target is specified. The native build guide gives the workbench package command, verified with the Linux GTK history tree test. Generated native test output is ignored at either package location.

Local verification covered a Linux development window, the full headless check, and NSGo Linux installer packaging. macOS and Windows signing were outside this local run.
