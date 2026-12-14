package history

import (
	"context"
	"fmt"
	"maps"
	"sort"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/ai"
	"github.com/Yangshifu1024/GitWave/internal/ui/changes"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/imagediff"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/rebase"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

type commitImageKey struct {
	sha     string
	parent  string
	path    string
	oldPath string
}

// CommitDetailsPane renders the lower half of History 1:1 matching legacy layout:
// Full-width Commit Header above Divider::HistoryFiles ->
// Horizontal Split [ Collapsible Directory Tree | Diff Toolbar + Diff/Blame ].
func CommitDetailsPane(st *state.AppState, rs *state.RepoUIState) {
	commitDiff := ui.NewSignal[*gitcli.DiffSummary](nil)

	imgView := imagediff.NewViewState("", nil, nil)
	imgTaskKey := "cimgdiff:" + rs.RepoID
	imgOwnerKey := "cimgdiff-view:" + rs.RepoID
	imgOwner := st.NextGeneration(imgOwnerKey)
	ui.OnCleanup(func() {
		if st.IsCurrentGeneration(imgOwnerKey, imgOwner) {
			st.CancelTask(imgTaskKey)
		}
	})
	ui.Watch(func() commitImageKey {
		if rs.DetailMode.Get() == state.DetailBlame {
			return commitImageKey{}
		}
		det := rs.CommitDetails.Get()
		selPath := rs.SelectedCommitFile.Get()
		if det == nil || selPath == "" || !imagediff.IsImagePath(selPath) {
			return commitImageKey{}
		}
		var (
			found   bool
			oldPath = selPath
		)
		for _, f := range det.Files {
			if f.Path == selPath {
				found = true
				if f.OldPath != nil && *f.OldPath != "" {
					oldPath = *f.OldPath
				}
				break
			}
		}
		if !found {
			return commitImageKey{}
		}
		parent := ""
		if len(det.Parents) > 0 {
			parent = det.Parents[0]
		}
		return commitImageKey{
			sha:     det.SHA,
			parent:  parent,
			path:    selPath,
			oldPath: oldPath,
		}
	}, func(cur, prev commitImageKey) {
		if cur.sha == "" || cur.path == "" {
			st.CancelTask(imgTaskKey)
			if prev.path != "" || imgView.Loading.Peek() {
				imgView.Loading.Set(false)
				imgView.OldMeta.Set(imagediff.ImageMeta{})
				imgView.NewMeta.Set(imagediff.ImageMeta{})
			}
			return
		}
		ws := st.ActiveWorkspace.Peek()
		if st.Ctx == nil || ws == nil {
			return
		}
		imgView.Path.Set(cur.path)
		imgView.OldMeta.Set(imagediff.ImageMeta{})
		imgView.NewMeta.Set(imagediff.ImageMeta{})
		imgView.Loading.Set(true)
		wsID, repoID := ws.ID, rs.RepoID
		state.RunTask(st, imgTaskKey, func(ctx context.Context) ([2]imagediff.ImageMeta, error) {
			var oldMeta imagediff.ImageMeta
			if cur.parent != "" {
				oldB, oldFound, oldErr := st.Ctx.ReadBlobAt(ctx, wsID, repoID, cur.parent, cur.oldPath, imagediff.MaxImageDiffBytes)
				oldMeta = imagediff.MetaFromLoad(oldB, oldFound, oldErr, state.IsFileTooLarge(oldErr))
			}
			newB, newFound, newErr := st.Ctx.ReadBlobAt(ctx, wsID, repoID, cur.sha, cur.path, imagediff.MaxImageDiffBytes)
			newMeta := imagediff.MetaFromLoad(newB, newFound, newErr, state.IsFileTooLarge(newErr))
			return [2]imagediff.ImageMeta{oldMeta, newMeta}, nil
		}, func(res [2]imagediff.ImageMeta, _ error) {
			imgView.OldMeta.Set(res[0])
			imgView.NewMeta.Set(res[1])
			imgView.Loading.Set(false)
		})
	})

	type verifiedCommit struct {
		sha       string
		signature *domain.CommitSignature
	}
	verified := ui.NewSignal(verifiedCommit{})
	signatureTask := "verify-signature:" + rs.RepoID
	ui.OnCleanup(func() { st.CancelTask(signatureTask) })
	ui.Watch(func() string { return rs.SelectedCommit.Get() }, func(sha, _ string) {
		verified.Set(verifiedCommit{})
		ws := st.ActiveWorkspace.Peek()
		if st.Ctx == nil || ws == nil || sha == "" {
			return
		}
		state.RunTask(st, signatureTask, func(ctx context.Context) (*domain.CommitSignature, error) {
			return st.Ctx.VerifyCommitSignature(ctx, ws.ID, rs.RepoID, sha)
		}, func(sig *domain.CommitSignature, err error) {
			if err != nil {
				st.ShowError(err)
				return
			}
			verified.Set(verifiedCommit{sha: sha, signature: sig})
		})
	})

	ui.Watch(func() string { return rs.SelectedCommit.Get() }, func(sha, _ string) {
		ws := st.ActiveWorkspace.Peek()
		if st.Ctx == nil || ws == nil || sha == "" {
			commitDiff.Set(nil)
			return
		}
		state.RunTask(st, "cdiff:"+rs.RepoID, func(ctx context.Context) (gitcli.DiffSummary, error) {
			return st.Ctx.GetCommitDiff(ctx, ws.ID, rs.RepoID, sha)
		}, func(diff gitcli.DiffSummary, err error) {
			if err != nil {
				commitDiff.Set(nil)
				return
			}
			cp := diff
			if cur := commitDiff.Peek(); cur == nil || !state.SameDiffSummary(*cur, cp) {
				commitDiff.Set(&cp)
			}
		})
	})

	ui.Dynamic(func() {
		det := rs.CommitDetails.Get()
		if det == nil {
			kit.EmptyState(
				st.Locale.TR("app.emptyState.noCommitTitle"),
				st.Locale.TR("app.emptyState.noCommitDescription"),
			)
			return
		}

		ui.Column().Style(kit.FillAll).Children(func() {
			// Full-width Commit Header above HistoryFiles split
			renderFullWidthCommitHeader(st, rs, det, func() *domain.CommitSignature {
				result := verified.Get()
				if result.sha == det.SHA {
					return result.signature
				}
				return nil
			})

			// Below header: Collapsible File Directory Tree | Diff/Blame Slot
			filesPane := func() {
				renderChangedFilesTree(st, rs, det)
			}

			rightPane := func() {
				ui.DynamicOn(func() state.DetailMode { return rs.DetailMode.Get() }, func(mode state.DetailMode) {
					if mode == state.DetailBlame {
						BlamePanel(st, rs)
						return
					}
					ui.Column().Style(kit.FillAll, s.MinWidth(0), s.MinHeight(0), s.Overflow(s.Clip)).Children(func() {
						renderHistoryDiffToolbar(st, rs, det, commitDiff)
						ui.Dynamic(func() {
							selPath := rs.SelectedCommitFile.Get()
							if selPath == "" {
								kit.EmptyState(
									func() string { return st.Locale.R("app.workbench.noFiles") },
									func() string { return det.SHA },
								)
								return
							}
							if imagediff.IsImagePath(selPath) {
								imagediff.RenderWithOptions(imgView, st.Locale, imagediff.RenderOptions{HidePath: true})
								return
							}
							summary := commitDiff.Get()
							if summary == nil {
								kit.EmptyState(func() string { return st.Locale.R("diff.preview.loading") }, func() string { return selPath })
								return
							}
							for _, fd := range summary.Files {
								if fd.Path == selPath {
									changes.RenderDomainFileDiff(st, rs, fd, false, nil)
									return
								}
							}
							kit.EmptyState(func() string { return st.Locale.R("diff.empty.noForPath", i18n.P("path", selPath)) }, func() string { return det.SHA })
						})
					})
				})
			}

			ui.Box().Style(s.Grow(1), s.Width(s.Fill), s.Height(s.Fill), s.MinWidth(0), s.MinHeight(0)).Children(func() {
				ui.SplitPercent(st.Layout.HistoryFilesPct, filesPane, rightPane).
					Reset(24).
					Limits(ui.SplitLimits{FirstMin: 180, SecondMin: 300}).
					Style(kit.FillAll)
			})
		})
	})
}

func renderFullWidthCommitHeader(st *state.AppState, rs *state.RepoUIState, det *domain.CommitDetails, signature func() *domain.CommitSignature) {
	ws := st.ActiveWorkspace.Peek()
	wsID := ""
	if ws != nil {
		wsID = ws.ID
	}

	fullMsg := strings.TrimSpace(det.MessageFull)
	subject := fullMsg
	hasBody := false
	if idx := strings.IndexByte(fullMsg, '\n'); idx >= 0 {
		subject = strings.TrimSpace(fullMsg[:idx])
		hasBody = strings.TrimSpace(fullMsg[idx+1:]) != ""
	}

	short := det.SHA
	if len(short) > 8 {
		short = short[:8]
	}

	ui.Column().Style(
		s.Padding(10, 14),
		s.Gap(6),
		kit.BorderBottom,
		s.Background(s.Palette.Surface),
	).Children(func() {
		ui.Row().Style(s.Gap(10), s.Align(s.Center), s.Width(s.Fill)).Children(func() {
			if hasBody {
				toggleLabel := func() string {
					if rs.CommitHeaderExpanded.Get() {
						return st.Locale.R("commits.header.collapseMessage")
					}
					return st.Locale.R("commits.header.expandMessage")
				}
				ui.Button("").
					Label(toggleLabel).
					Tooltip(toggleLabel).
					Style(
						s.Height(26),
						s.Width(28),
						s.Padding(0),
						s.Justify(s.Center),
						s.Align(s.Center),
						s.Background(s.Transparent),
						s.BorderWidth(0),
						s.Hover(s.Background(s.Palette.SurfaceHover)),
					).
					OnClick(func() {
						rs.CommitHeaderExpanded.Update(func(v bool) bool { return !v })
					}).
					Children(func() {
						ui.Icon(icons.ChevronRight).Style(
							s.Width(14),
							s.Height(14),
							s.Dynamic(func() s.Attr {
								if rs.CommitHeaderExpanded.Get() {
									return s.Rotate(90)
								}
								return s.Rotate(0)
							}),
						)
					})
			}
			ui.Column().Style(s.Grow(1), s.Gap(2)).Children(func() {
				ui.Text(subject).Style(s.FontSize(13), s.FontWeight(s.Semibold), s.SingleLine(true))
				ui.Row().Style(s.Gap(10), s.Align(s.Center), s.Wrap(true)).Children(func() {
					ui.Text(fmt.Sprintf("%s <%s>", det.Author, det.AuthorEmail)).Style(kit.MutedSmall)
					ui.Text(st.FormatUnixTimestamp(det.Time)).Style(kit.MutedSmall)
					ui.Dynamic(func() {
						if sig := signature(); sig != nil {
							key := "commits.signature.unverified"
							switch sig.Status {
							case domain.SignatureVerified:
								key = "commits.signature.verified"
							case domain.SignatureInvalid:
								key = "commits.signature.invalid"
							}
							ui.Badge(st.Locale.TR(key)).Tooltip(strings.TrimSpace(sig.Signer + "\n" + sig.Fingerprint))
						}
					})
					ui.Text(short).Style(s.Font(theme.DefaultMonoFamily), s.FontSize(11), s.TextColor(s.Palette.TextMuted))
				})
			})

			ui.Button("").Disabled(st.Ctx == nil || wsID == "").OnClick(func() {
				ai.OpenPreview(st, "commit_explain", func(ctx context.Context) (app.AIPreviewPayload, error) {
					return st.Ctx.BuildCommitExplainPreview(ctx, wsID, rs.RepoID, det.SHA)
				}, st.Locale.T("commits.action.copy"), func(resp string) {
					ui.Current().WriteClipboard(resp)
					ui.Current().Toast(st.Locale.T("commits.explain.copied"))
				})
			}).Children(func() {
				icons.Render(icons.Sparkles, 13)
				ui.Text(st.Locale.TR("commits.header.explain")).Style(s.FontSize(12))
			})

			ui.Dynamic(func() {
				ui.MenuButton(st.Locale.R("commits.header.moreActions"), func(m *ui.Menu) {
					m.Item(st.Locale.T("commits.menu.checkoutCommit")).Disabled(st.Ctx == nil || wsID == "").OnClick(func() {
						state.RunMutation(st, rs.RepoID, func(ctx context.Context) (struct{}, error) {
							return struct{}{}, st.Ctx.CheckoutCommit(ctx, wsID, rs.RepoID, det.SHA, false)
						}, func(_ struct{}, err error) {
							if err != nil {
								st.ShowError(err)
							}
							st.RefreshActiveRepo()
						})
					})
					m.Item(st.Locale.T("commits.menu.cherryPick")).Disabled(st.Ctx == nil || wsID == "").OnClick(func() {
						state.RunMutation(st, rs.RepoID, func(ctx context.Context) (struct{}, error) {
							return struct{}{}, st.Ctx.CherryPickCommit(ctx, wsID, rs.RepoID, det.SHA)
						}, func(_ struct{}, err error) {
							if err != nil {
								st.ShowError(err)
							}
							st.RefreshActiveRepo()
						})
					})
					m.Item(st.Locale.T("commits.menu.revert")).Disabled(st.Ctx == nil || wsID == "").OnClick(func() {
						st.OpenConfirm(
							st.Locale.T("commits.revert.confirmTitle", i18n.P("sha", short)),
							st.Locale.T("commits.revert.confirmDescription", i18n.P("subject", subject)),
							st.Locale.T("commits.action.revert"),
							false,
							func() {
								state.RunMutation(st, rs.RepoID, func(ctx context.Context) (struct{}, error) {
									return struct{}{}, st.Ctx.RevertCommit(ctx, wsID, rs.RepoID, det.SHA)
								}, func(_ struct{}, err error) {
									if err != nil {
										st.ShowError(err)
									}
									st.RefreshActiveRepo()
								})
							},
						)
					})
					m.Item(st.Locale.T("commits.menu.resetToHere")).Disabled(st.Ctx == nil || wsID == "").OnClick(func() {
						st.ResetCommitTarget.Set(det.SHA)
						st.OpenDialog(state.DialogResetCommit)
					})
					m.Item(st.Locale.T("branches.menu.interactiveRebase")).Disabled(st.Ctx == nil || wsID == "").OnClick(func() {
						base := det.SHA + "^"
						if len(det.Parents) > 0 {
							base = det.Parents[0]
						}
						rebase.OpenInteractiveRebase(st, base)
					})
					m.Separator()
					m.Item(st.Locale.T("commits.menu.copySha")).OnClick(func() {
						ui.Current().WriteClipboard(det.SHA)
						ui.Current().Toast(st.Locale.T("commits.menu.copied"))
					})
					m.Item(st.Locale.T("commits.menu.copyInfo")).OnClick(func() {
						info := fmt.Sprintf("%s\nAuthor: %s <%s>\nDate: %s\n\n%s",
							det.SHA, det.Author, det.AuthorEmail, st.FormatUnixTimestamp(det.Time), det.MessageFull)
						ui.Current().WriteClipboard(info)
						ui.Current().Toast(st.Locale.T("commits.menu.copied"))
					})
				})
			})
		})

		ui.Show(func() bool { return hasBody && rs.CommitHeaderExpanded.Get() }, func() {
			ui.Text(fullMsg).Style(s.Font(theme.DefaultMonoFamily), s.FontSize(11), s.TextColor(s.Palette.TextMuted), s.Padding(4, 0, 0, 0))
		})
	})
}

func renderHistoryDiffToolbar(st *state.AppState, rs *state.RepoUIState, det *domain.CommitDetails, commitDiff *ui.Signal[*gitcli.DiffSummary]) {
	layoutMode := ui.NewSignal(0)
	if rs.SplitDiff.Peek() {
		layoutMode.Set(1)
	}
	ui.Watch(func() int { return layoutMode.Get() }, func(m, _ int) {
		rs.SplitDiff.Set(m == 1)
	})

	isImage := func() bool {
		return imagediff.IsImagePath(rs.SelectedCommitFile.Get())
	}

	ui.Row().Style(
		s.Height(40),
		s.Width(s.Fill),
		s.Padding(0, 10),
		s.Gap(8),
		s.Align(s.Center),
		kit.BorderBottom,
	).Children(func() {
		ui.Text(func() string {
			if p := rs.SelectedCommitFile.Get(); p != "" {
				return p
			}
			return st.Locale.R("app.workbench.displayDiff")
		}).Tooltip(func() string { return rs.SelectedCommitFile.Get() }).
			Style(s.FontSize(12), s.FontWeight(s.Semibold), s.SingleLine(true), s.Grow(1), s.MinWidth(0))

		ui.Dynamic(func() {
			p := rs.SelectedCommitFile.Get()
			if p == "" || imagediff.IsImagePath(p) {
				return
			}
			for _, f := range det.Files {
				if f.Path == p {
					if add, del, ok := f.LineCounts(); ok {
						kit.DiffStatPill(add, del)
					}
					return
				}
			}
			_ = commitDiff
		})

		ui.Show(func() bool { return !isImage() }, func() {
			ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
				ui.Button(st.Locale.TR("diff.file.blame")).Disabled(func() bool { return rs.SelectedCommitFile.Get() == "" }).OnClick(func() {
					if ws := st.ActiveWorkspace.Peek(); ws != nil && rs.SelectedCommitFile.Peek() != "" {
						st.LoadBlame(ws.ID, rs.RepoID, rs.SelectedCommitFile.Peek())
					}
				})

				ui.Dynamic(func() {
					ui.Segmented(layoutMode, st.Locale.R("app.workbench.unified"), st.Locale.R("app.workbench.sideBySide"))
				})
			})
		})
	})
}

type dirTreeNode struct {
	name     string
	fullPath string
	dirs     []*dirTreeNode
	files    []domain.FileSummary
}

func buildFilesTree(files []domain.FileSummary) *dirTreeNode {
	root := &dirTreeNode{}
	dirMap := map[string]*dirTreeNode{"": root}

	var ensureDir func(p string) *dirTreeNode
	ensureDir = func(p string) *dirTreeNode {
		if n, ok := dirMap[p]; ok {
			return n
		}
		parentPath := ""
		name := p
		if idx := strings.LastIndexByte(p, '/'); idx >= 0 {
			parentPath = p[:idx]
			name = p[idx+1:]
		}
		parent := ensureDir(parentPath)
		n := &dirTreeNode{name: name, fullPath: p}
		parent.dirs = append(parent.dirs, n)
		dirMap[p] = n
		return n
	}

	for _, f := range files {
		dirPath := ""
		if idx := strings.LastIndexByte(f.Path, '/'); idx >= 0 {
			dirPath = f.Path[:idx]
		}
		node := ensureDir(dirPath)
		node.files = append(node.files, f)
	}

	var sortTree func(n *dirTreeNode)
	sortTree = func(n *dirTreeNode) {
		sort.Slice(n.dirs, func(i, j int) bool { return n.dirs[i].name < n.dirs[j].name })
		sort.Slice(n.files, func(i, j int) bool { return n.files[i].Path < n.files[j].Path })
		for _, d := range n.dirs {
			sortTree(d)
		}
	}
	sortTree(root)
	return root
}

func collectDirPaths(n *dirTreeNode) []string {
	var out []string
	var walk func(cur *dirTreeNode)
	walk = func(cur *dirTreeNode) {
		for _, d := range cur.dirs {
			out = append(out, d.fullPath)
			walk(d)
		}
	}
	walk(n)
	return out
}

func ancestorDirSet(filePath string) map[string]bool {
	out := make(map[string]bool)
	for i := 0; i < len(filePath); i++ {
		if filePath[i] == '/' && i > 0 {
			out[filePath[:i]] = true
		}
	}
	return out
}

type treeRowKey struct {
	path      string
	directory bool
}

type changedTreeRow struct {
	dir      *dirTreeNode
	file     *domain.FileSummary
	depth    int
	expanded bool
}

func visibleTreeRows(root *dirTreeNode, expanded map[string]bool) []changedTreeRow {
	// Count whole file slices without visiting individual files. This reserves one
	// exact allocation even when expanding a single directory with 100,000 files.
	var count func(*dirTreeNode) int
	count = func(node *dirTreeNode) int {
		n := len(node.files) + len(node.dirs)
		for _, dir := range node.dirs {
			if expanded[dir.fullPath] {
				n += count(dir)
			}
		}
		return n
	}
	rows := make([]changedTreeRow, 0, count(root))
	var walk func(*dirTreeNode, int)
	walk = func(node *dirTreeNode, depth int) {
		for _, dir := range node.dirs {
			open := expanded[dir.fullPath]
			rows = append(rows, changedTreeRow{dir: dir, depth: depth, expanded: open})
			if open {
				walk(dir, depth+1)
			}
		}
		for i := range node.files {
			rows = append(rows, changedTreeRow{file: &node.files[i], depth: depth})
		}
	}
	walk(root, 0)
	return rows
}

func renderChangedFilesTree(st *state.AppState, rs *state.RepoUIState, det *domain.CommitDetails) {
	tree := buildFilesTree(det.Files)
	allDirs := collectDirPaths(tree)

	targetFile := rs.SelectedCommitFile.Peek()
	hasTarget := false
	if targetFile != "" {
		for _, f := range det.Files {
			if f.Path == targetFile {
				hasTarget = true
				break
			}
		}
	}
	if !hasTarget {
		targetFile = domain.FirstTreeFilePath(det.Files)
	}
	expandedDirs := ui.NewSignalFunc(ancestorDirSet(targetFile), nil)

	areAllExpanded := func() bool {
		if len(allDirs) == 0 {
			return false
		}
		exp := expandedDirs.Get()
		for _, d := range allDirs {
			if !exp[d] {
				return false
			}
		}
		return true
	}

	ui.Column().Style(kit.FillAll).Children(func() {
		ui.Row().Style(
			s.Height(40),
			s.Width(s.Fill),
			s.Padding(0, 6, 0, 10),
			s.Align(s.Center),
			s.Justify(s.SpaceBetween),
			kit.BorderBottom,
		).Children(func() {
			ui.Text(func() string {
				return fmt.Sprintf("%s (%d)", st.Locale.R("app.workbench.files"), len(det.Files))
			}).Style(s.FontSize(11), s.FontWeight(s.Semibold), s.TextColor(s.Palette.TextMuted), s.SingleLine(true))

			toggleLabel := func() string {
				if areAllExpanded() {
					return st.Locale.R("app.workbench.collapseFolders")
				}
				return st.Locale.R("app.workbench.expandFolders")
			}
			ui.Button("").
				Label(toggleLabel).
				Tooltip(toggleLabel).
				Disabled(len(allDirs) == 0).
				Style(
					s.Height(26),
					s.Width(28),
					s.Padding(0),
					s.Justify(s.Center),
					s.Align(s.Center),
					s.Background(s.Transparent),
					s.BorderWidth(0),
					s.Hover(s.Background(s.Palette.SurfaceHover)),
				).
				Children(func() {
					ui.Dynamic(func() {
						if areAllExpanded() {
							icons.Render(icons.CollapseAll, 14)
						} else {
							icons.Render(icons.ExpandAll, 14)
						}
					})
				}).
				OnClick(func() {
					cur := expandedDirs.Peek()
					allOpen := len(allDirs) > 0
					for _, d := range allDirs {
						if !cur[d] {
							allOpen = false
							break
						}
					}
					if allOpen {
						expandedDirs.Set(map[string]bool{})
						return
					}
					next := make(map[string]bool, len(allDirs))
					for _, d := range allDirs {
						next[d] = true
					}
					expandedDirs.Set(next)
				})
		})

		rows := ui.NewMemoFunc(func() []changedTreeRow {
			return visibleTreeRows(tree, expandedDirs.Get())
		}, nil)
		ui.List(rows, func(row changedTreeRow) treeRowKey {
			if row.dir != nil {
				return treeRowKey{path: row.dir.fullPath, directory: true}
			}
			return treeRowKey{path: row.file.Path}
		}, func(item changedTreeRow, _ ui.ListRow) {
			depth := item.depth
			if d := item.dir; d != nil {
				isExpanded := item.expanded
				padL := float32(6 + depth*12)
				ui.Row().Style(
					s.Padding(4, 8, 4, padL),
					s.Gap(5),
					s.Align(s.Center),
					s.Radius(6),
					s.Hover(s.Background(s.Palette.SurfaceHover)),
				).Children(func() {
					chev := icons.ChevronRight
					folder := icons.Folder
					if isExpanded {
						chev = icons.ChevronDown
						folder = icons.FolderOpen
					}
					ui.Icon(chev).Style(s.Width(11), s.Height(11), s.TextColor(s.Palette.TextMuted))
					ui.Icon(folder).Style(s.Width(13), s.Height(13), s.TextColor(s.Palette.TextMuted))
					ui.Text(d.name).Style(s.FontSize(12), s.SingleLine(true))
				}).OnClick(func() {
					next := maps.Clone(expandedDirs.Peek())
					next[d.fullPath] = !isExpanded
					expandedDirs.Set(next)
				})
				return
			}
			f := item.file
			fileName := f.Path
			if idx := strings.LastIndexByte(f.Path, '/'); idx >= 0 {
				fileName = f.Path[idx+1:]
			}
			padL := float32(10 + depth*12)
			row := ui.Row().Style(
				s.Padding(4, 8, 4, padL),
				s.Gap(6),
				s.Align(s.Center),
				s.Radius(6),
				s.Dynamic(func() s.Attr {
					if rs.SelectedCommitFile.Get() == f.Path {
						return s.Background(s.Palette.Selection)
					}
					return s.Attr{}
				}),
				s.Hover(s.Background(s.Palette.SurfaceHover)),
			).Children(func() {
				kit.FileStatusIcon(string(f.Kind))
				ui.Text(fileName).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1))
				if add, del, ok := f.LineCounts(); ok {
					kit.DiffStatPill(add, del)
				}
			}).OnClick(func() {
				rs.SelectedCommitFile.Set(f.Path)
				rs.DetailMode.Set(state.DetailDiff)
			})
			row.ContextMenu(func(m *ui.Menu) {
				m.Item(st.Locale.T("commits.inspect.fileHistory")).OnClick(func() { rs.OpenFileHistory(f.Path) })
			})
			if f.OldPath != nil && *f.OldPath != "" {
				row.Tooltip(fmt.Sprintf("%s → %s", *f.OldPath, f.Path))
			} else {
				row.Tooltip(f.Path)
			}
		}).RowHeight(26).Style(s.Grow(1), s.Width(s.Fill), s.Padding(4))
	})
}
