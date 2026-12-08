package workbench

import (
	"context"
	"errors"
	"fmt"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/infra/exttools"
	"github.com/Yangshifu1024/GitWave/internal/ui/branches"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// TitleBarHeight is the fixed 38-DIP height of the custom integrated workbench titlebar.
const TitleBarHeight = 38

// TitleBar renders the 1:1 legacy custom titlebar aligned vertically with macOS traffic lights:
// Left = Brand + External Tools (Open Folder / Terminal SplitButton / Editor SplitButton);
// Center = Global status text;
// Right = Stash + independent Fetch / Pull (behind badge) / Push (ahead badge) buttons.
func TitleBar(st *state.AppState) {
	c := ui.Current()
	tb := c.TitleBar()
	winSize := c.Size()

	compactControls := func() bool { return winSize.Get().Width < 1136 }
	compactTitle := func() bool { return winSize.Get().Width < 1296 }

	row := ui.Row().DragWindow().Style(s.Dynamic(func() s.Attr {
		b := tb.Get()
		leftPad := b.Left + 10
		rightPad := b.Right + 10
		h := float32(TitleBarHeight)
		if b.Bottom > 0 && h < b.Bottom+4 {
			h = b.Bottom + 4
		}
		border := s.Of(s.BorderWidth(0, 0, 1, 0), s.BorderColor(s.Palette.Border))
		if st.Theme.Palette.Get().Style.IsLiquid() {
			border = s.BorderWidth(0)
		}
		return s.Of(
			s.Height(h),
			s.Width(s.Fill),
			s.Padding(0, rightPad, 0, leftPad),
			s.Gap(8),
			s.Align(s.Center),
			border,
		)
	}))
	kit.ApplyGlassChrome(row, st.Theme, "title", 0.35)

	row.Children(func() {
		// Left: GitWave Brand + Non-macOS Inline Menus + External Tools
		ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
			ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
				ui.Icon(icons.Branch).Style(s.Width(16), s.Height(16), s.TextColor(s.Palette.Accent))
				ui.Show(func() bool { return !compactTitle() }, func() {
					ui.Text("GitWave").Style(s.FontSize(15), s.FontWeight(s.Bold), s.SingleLine(true))
				})
			})

			TitleBarMenus(st)

			// External Tools: Open Folder + Terminal picker + Editor picker
			activeRepoReady := func() bool {
				r := st.ActiveRepoReactive()
				return r == nil || r.Status != domain.RepoStatusActive
			}

			ui.Box().Style(s.Width(1), s.Height(16), s.Background(s.Palette.Border), s.Margin(0, 4))

			kit.ToolbarIconButton(icons.FolderOpen, st.Locale.TR("menu.repository.openFolder"), func() {
				if r := st.ActiveRepo(); r != nil && st.Ctx != nil && st.Ctx.ExtTools != nil {
					if err := st.Ctx.ExtTools.OpenInFileManager(r.Path); err != nil {
						st.ShowError(err)
					}
				}
			}).Disabled(activeRepoReady)

			renderToolSplitButton(st, true, activeRepoReady)
			renderToolSplitButton(st, false, activeRepoReady)
		})

		// Center: Global Status / Error Pill
		ui.Box().Style(s.Grow(1), s.Justify(s.Center), s.Align(s.Center)).Children(func() {
			ui.Dynamic(func() {
				errMsg := st.ErrorBanner.Get()
				if errMsg != "" {
					ui.Row().Style(
						s.Gap(6),
						s.Padding(2, 8),
						s.Radius(6),
						s.Align(s.Center),
						s.Background(s.Palette.Danger.Alpha(0.14)),
					).Children(func() {
						ui.Icon(icons.AlertTriangle).Style(s.Width(12), s.Height(12), s.TextColor(s.Palette.Danger))
						ui.Text(errMsg).Style(s.FontSize(11), s.TextColor(s.Palette.Danger), s.SingleLine(true), s.MaxWidth(380)).Tooltip(errMsg)
						kit.ToolbarIconButton(icons.Close, st.Locale.TR("app.workbench.dismissError"), func() {
							st.ClearError()
						})
					})
					return
				}
				status := st.StatusText.Get()
				if status == "" {
					ui.Text(st.Locale.TR("app.workbench.ready")).Style(
						s.FontSize(11),
						s.TextColor(s.Palette.TextMuted),
						s.SingleLine(true),
						s.MaxWidth(360),
					)
				} else {
					ui.Text(status).Style(
						s.FontSize(11),
						s.TextColor(s.Palette.TextMuted),
						s.SingleLine(true),
						s.MaxWidth(360),
					).Tooltip(status)
				}
			})
		})

		// Right: Stash + Fetch + Pull (behind badge) + Push (ahead badge)
		ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
			syncDisabled := func() bool {
				r := st.ActiveRepoReactive()
				if r == nil || r.Status != domain.RepoStatusActive {
					return true
				}
				return st.RepoState(r.ID).SyncRunning.Get()
			}
			isSyncOp := func(op state.SyncOp) func() bool {
				return func() bool {
					r := st.ActiveRepoReactive()
					if r == nil || r.Status != domain.RepoStatusActive {
						return false
					}
					rs := st.RepoState(r.ID)
					return rs.SyncRunning.Get() && rs.SyncOp.Get() == op
				}
			}

			// Stash create quick button
			ui.Button("").Style(s.Height(26), s.Padding(0, 8), s.Align(s.Center)).Tooltip(st.Locale.TR("changes.stash.buttonTitle")).Disabled(func() bool {
				r := st.ActiveRepoReactive()
				if r == nil || r.Status != domain.RepoStatusActive {
					return true
				}
				return st.RepoState(r.ID).ChangeCount() == 0
			}).OnClick(func() {
				st.OpenDialog(state.DialogStashCreate)
			}).Children(func() {
				icons.Render(icons.Archive, 14)
				ui.Show(func() bool { return !compactControls() }, func() {
					ui.Text(st.Locale.TR("changes.stash.title")).Style(s.FontSize(12), s.SingleLine(true))
				})
			})

			// Fetch / Pull / Push buttons
			renderSyncButton(st, compactControls, syncDisabled, isSyncOp, state.SyncOpFetch, icons.Fetch, "status.sync.fetch", "status.sync.fetchTooltip", nil, func() {
				branches.Fetch(st)
			})
			renderSyncButton(st, compactControls, syncDisabled, isSyncOp, state.SyncOpPull, icons.ArrowDown, "status.sync.pull", "status.sync.pullTooltip", func() uint32 {
				return activeAheadBehind(st, false)
			}, func() {
				st.OpenDialog(state.DialogPullOptions)
			})
			renderSyncButton(st, compactControls, syncDisabled, isSyncOp, state.SyncOpPush, icons.ArrowUp, "status.sync.push", "status.sync.pushTooltip", func() uint32 {
				return activeAheadBehind(st, true)
			}, func() {
				st.OpenDialog(state.DialogPushOptions)
			})
		})
	})
}

func renderSyncButton(
	st *state.AppState,
	compactControls func() bool,
	disabled func() bool,
	isSyncOp func(state.SyncOp) func() bool,
	op state.SyncOp,
	icon *ui.SVG,
	labelKey string,
	tooltipKey string,
	badgeCount func() uint32,
	onClick func(),
) {
	ui.Button("").Style(s.Height(26), s.Padding(0, 8), s.Align(s.Center)).Tooltip(st.Locale.TR(tooltipKey)).Disabled(disabled).OnClick(onClick).Children(func() {
		ui.Box().Style(s.Width(14), s.Height(14), s.Justify(s.Center), s.Align(s.Center)).Children(func() {
			ui.Show(isSyncOp(op), func() {
				ui.Spinner().Style(s.FontSize(11))
			}, func() {
				icons.Render(icon, 14)
			})
		})
		ui.Show(func() bool { return !compactControls() }, func() {
			ui.Text(st.Locale.TR(labelKey)).Style(s.FontSize(12), s.SingleLine(true))
		})
		if badgeCount != nil {
			ui.Show(func() bool { return badgeCount() > 0 }, func() {
				ui.Badge(func() string { return fmt.Sprintf("%d", badgeCount()) })
			})
		}
	})
}

func availableTools(list []exttools.ToolInfo) []exttools.ToolInfo {
	out := make([]exttools.ToolInfo, 0, len(list))
	for _, item := range list {
		if item.Available {
			out = append(out, item)
		}
	}
	return out
}

func resolveEffectiveToolID(preferred string, available []exttools.ToolInfo) string {
	for _, item := range available {
		if item.ID == preferred {
			return preferred
		}
	}
	if len(available) > 0 {
		return available[0].ID
	}
	return ""
}

func openPreferredExternalTool(st *state.AppState, repoPath string, isTerminal bool) {
	if st == nil || st.Ctx == nil || st.Ctx.ExtTools == nil || repoPath == "" {
		return
	}
	var pref string
	var list []exttools.ToolInfo
	noneKey := "workspace.openEditor.noneDetected"
	if isTerminal {
		pref = st.PreferredTerminal.Peek()
		list = availableTools(st.DetectedTerminals.Peek())
		noneKey = "workspace.openTerminal.noneDetected"
	} else {
		pref = st.PreferredEditor.Peek()
		list = availableTools(st.DetectedEditors.Peek())
	}
	toolID := resolveEffectiveToolID(pref, list)
	if toolID == "" {
		st.ShowError(errors.New(st.Locale.T(noneKey)))
		return
	}
	var err error
	if isTerminal {
		err = st.Ctx.ExtTools.OpenInTerminal(toolID, repoPath)
	} else {
		err = st.Ctx.ExtTools.OpenInEditor(toolID, repoPath)
	}
	if err != nil {
		st.ShowError(err)
	}
}

func renderToolSplitButton(st *state.AppState, isTerminal bool, disabled func() bool) {
	split := ui.SplitButton("")
	split.Group.Disabled(disabled).Style(s.Height(26), s.Align(s.Stretch))
	split.Button.Style(s.Height(26), s.Padding(0, 8), s.Align(s.Center))
	split.Arrow.Style(s.Height(26), s.Align(s.Center))
	tip := st.Locale.TR("menu.repository.openEditor")
	if isTerminal {
		tip = st.Locale.TR("menu.repository.openTerminal")
	}
	split.Button.Tooltip(tip).Children(func() {
		ui.Dynamic(func() {
			var pref string
			var rawList []exttools.ToolInfo
			if isTerminal {
				pref = st.PreferredTerminal.Get()
				rawList = st.DetectedTerminals.Get()
			} else {
				pref = st.PreferredEditor.Get()
				rawList = st.DetectedEditors.Get()
			}
			iconID := resolveEffectiveToolID(pref, availableTools(rawList))
			icons.RenderTool(iconID, isTerminal, 16)
		})
	}).OnClick(func() {
		repo := st.ActiveRepo()
		if repo == nil {
			return
		}
		openPreferredExternalTool(st, repo.Path, isTerminal)
	})
	split.Arrow.Menu(func(m *ui.Menu) {
		var rawList []exttools.ToolInfo
		var pref string
		if isTerminal {
			rawList = st.DetectedTerminals.Peek()
			pref = st.PreferredTerminal.Peek()
		} else {
			rawList = st.DetectedEditors.Peek()
			pref = st.PreferredEditor.Peek()
		}
		list := availableTools(rawList)
		if len(list) == 0 {
			key := "workspace.openEditor.noneDetected"
			if isTerminal {
				key = "workspace.openTerminal.noneDetected"
			}
			m.Item(st.Locale.T(key)).Disabled(true)
			return
		}
		cur := resolveEffectiveToolID(pref, list)
		for _, item := range list {
			tool := item
			m.Item(tool.Name).Checked(tool.ID == cur).OnClick(func() {
				if isTerminal {
					st.PreferredTerminal.Set(tool.ID)
					if st.Ctx != nil {
						_ = st.Ctx.SavePreference(context.Background(), domain.TerminalKey, tool.ID)
					}
					if repo := st.ActiveRepo(); repo != nil && st.Ctx != nil && st.Ctx.ExtTools != nil {
						if err := st.Ctx.ExtTools.OpenInTerminal(tool.ID, repo.Path); err != nil {
							st.ShowError(err)
						}
					}
				} else {
					st.PreferredEditor.Set(tool.ID)
					if st.Ctx != nil {
						_ = st.Ctx.SavePreference(context.Background(), domain.EditorKey, tool.ID)
					}
					if repo := st.ActiveRepo(); repo != nil && st.Ctx != nil && st.Ctx.ExtTools != nil {
						if err := st.Ctx.ExtTools.OpenInEditor(tool.ID, repo.Path); err != nil {
							st.ShowError(err)
						}
					}
				}
			})
		}
	})
}

func activeAheadBehind(st *state.AppState, ahead bool) uint32 {
	r := st.ActiveRepoReactive()
	if r == nil {
		return 0
	}
	rs := st.RepoState(r.ID)
	for _, b := range rs.Branches.Get() {
		if b.IsCurrent {
			if ahead {
				return b.Ahead
			}
			return b.Behind
		}
	}
	wc := rs.WorkingCopy.Get()
	if ahead {
		return wc.Ahead
	}
	return wc.Behind
}
