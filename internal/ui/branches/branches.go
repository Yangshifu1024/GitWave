package branches

import (
	"context"
	"errors"
	"fmt"
	"sort"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/rebase"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

// NewBranchDialog renders a prompt to create and optionally check out a new branch.
func NewBranchDialog(st *state.AppState, open *ui.Signal[bool], fromSHA *ui.Signal[string]) {
	name := ui.NewSignal("")
	checkout := ui.NewSignal(true)

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(420), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("menu.branch.new.text")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Show(func() bool { return fromSHA.Get() != "" }, func() {
			ui.Text(func() string {
				sha := fromSHA.Get()
				if len(sha) > 7 {
					sha = sha[:7]
				}
				return st.Locale.R("branches.newBranch.fromCommit", i18n.P("sha", sha))
			}).Style(kit.MutedSmall)
		})
		ui.Dynamic(func() {
			ui.TextInput(name).Placeholder(st.Locale.R("branches.newBranch.placeholder"))
			ui.Checkbox(checkout, st.Locale.R("branches.newBranch.checkout"))
		})
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { open.Set(false) })
			ui.PrimaryButton(st.Locale.TR("branches.newBranch.create")).Disabled(func() bool {
				return strings.TrimSpace(name.Get()) == ""
			}).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				branchName := strings.TrimSpace(name.Peek())
				base := strings.TrimSpace(fromSHA.Peek())
				if st.Ctx == nil || ws == nil || repo == nil || branchName == "" {
					return
				}
				doCheckout := checkout.Peek()
				open.Set(false)
				state.RunTask(st, "branch-create", func(ctx context.Context) (struct{}, error) {
					if err := st.Ctx.CreateBranch(ctx, ws.ID, repo.ID, branchName, base, false); err != nil {
						return struct{}{}, err
					}
					if doCheckout {
						return struct{}{}, st.Ctx.CheckoutBranch(ctx, ws.ID, repo.ID, branchName, false)
					}
					return struct{}{}, nil
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					name.Set("")
					fromSHA.Set("")
					st.RefreshActiveRepo()
				})
			})
		})
	})
}

type branchFolderNode struct {
	name     string
	fullPath string
	folders  []*branchFolderNode
	leaves   []domain.BranchInfo
}

func buildBranchTree(branches []domain.BranchInfo) *branchFolderNode {
	root := &branchFolderNode{}
	folderIndex := map[string]*branchFolderNode{"": root}

	var ensureFolder func(path string) *branchFolderNode
	ensureFolder = func(path string) *branchFolderNode {
		if n, ok := folderIndex[path]; ok {
			return n
		}
		parentPath := ""
		name := path
		if idx := strings.LastIndex(path, "/"); idx >= 0 {
			parentPath = path[:idx]
			name = path[idx+1:]
		}
		parent := ensureFolder(parentPath)
		node := &branchFolderNode{name: name, fullPath: path}
		parent.folders = append(parent.folders, node)
		folderIndex[path] = node
		return node
	}

	for _, b := range branches {
		if idx := strings.LastIndex(b.Name, "/"); idx > 0 {
			folder := ensureFolder(b.Name[:idx])
			folder.leaves = append(folder.leaves, b)
		} else {
			root.leaves = append(root.leaves, b)
		}
	}

	var sortNode func(n *branchFolderNode)
	sortNode = func(n *branchFolderNode) {
		sort.Slice(n.folders, func(i, j int) bool { return n.folders[i].name < n.folders[j].name })
		sort.Slice(n.leaves, func(i, j int) bool { return n.leaves[i].Name < n.leaves[j].Name })
		for _, f := range n.folders {
			sortNode(f)
		}
	}
	sortNode(root)
	return root
}

// SidebarList renders Local and Remote branch trees inside the collapsible Branches section.
// Single click selects the branch and locates its latest commit in History;
// double click safely checks out non-current branches; right-click opens the full context menu.
func SidebarList(st *state.AppState, rs *state.RepoUIState, newBranchOpen *ui.Signal[bool], newFromSHA *ui.Signal[string]) {
	renameOpen := ui.NewSignal(false)
	renameOld := ui.NewSignal("")
	renameNew := ui.NewSignal("")
	upstreamOpen := ui.NewSignal(false)
	upstreamBranch := ui.NewSignal("")
	upstreamRef := ui.NewSignal("")
	deleteOpen := ui.NewSignal(false)
	deleteTarget := ui.NewSignal(domain.BranchInfo{})
	deleteForce := ui.NewSignal(false)
	deleteAlsoRemote := ui.NewSignal(false)
	deleteRemoteTarget := ui.NewSignal(remoteBranchTarget{})
	localOpen := rs.LocalBranchesOpen
	if localOpen == nil {
		localOpen = ui.NewSignal(true)
	}
	remoteOpen := rs.RemoteBranchesOpen
	if remoteOpen == nil {
		remoteOpen = ui.NewSignal(false)
	}
	folderCollapsed := ui.NewSignalFunc(map[string]bool{}, nil)

	ui.Dialog(renameOpen, func(panel ui.Element) {
		panel.Style(s.Width(400), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("branches.rename.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Text(func() string { return st.Locale.R("branches.rename.renaming", i18n.P("name", renameOld.Get())) }).Style(kit.MutedSmall)
		ui.TextInput(renameNew).Placeholder(st.Locale.TR("branches.newBranch.placeholder"))
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { renameOpen.Set(false) })
			ui.PrimaryButton(st.Locale.TR("common.save")).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				oldN, newN := renameOld.Peek(), strings.TrimSpace(renameNew.Peek())
				if st.Ctx == nil || ws == nil || repo == nil || newN == "" {
					return
				}
				renameOpen.Set(false)
				state.RunTask(st, "branch-rename", func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.RenameBranch(ctx, ws.ID, repo.ID, oldN, newN, false)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
					}
					st.RefreshActiveRepo()
				})
			})
		})
	})

	ui.Dialog(upstreamOpen, func(panel ui.Element) {
		panel.Style(s.Width(420), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("branches.tracking.confirm")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Text(func() string {
			return st.Locale.R("branches.deleteDialog.branchLabel") + ": " + upstreamBranch.Get()
		}).Style(kit.MutedSmall)
		ui.TextInput(upstreamRef).Placeholder(st.Locale.TR("branches.tracking.placeholder"))
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { upstreamOpen.Set(false) })
			ui.PrimaryButton(st.Locale.TR("common.save")).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				bName := upstreamBranch.Peek()
				ref := strings.TrimSpace(upstreamRef.Peek())
				if st.Ctx == nil || ws == nil || repo == nil {
					return
				}
				upstreamOpen.Set(false)
				state.RunTask(st, "branch-upstream", func(ctx context.Context) (struct{}, error) {
					var ptr *string
					if ref != "" {
						ptr = &ref
					}
					return struct{}{}, st.Ctx.SetBranchUpstream(ctx, ws.ID, repo.ID, bName, ptr)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
					}
					st.RefreshActiveRepo()
				})
			})
		})
	})

	ui.Dialog(deleteOpen, func(panel ui.Element) {
		panel.Style(s.Width(440), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("branches.deleteDialog.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Text(func() string {
			return st.Locale.R("branches.deleteDialog.confirmLocal", i18n.P("name", deleteTarget.Get().Name))
		}).Style(s.FontSize(13))
		ui.Dynamic(func() {
			ui.Checkbox(deleteForce, st.Locale.R("branches.deleteDialog.forceDelete"))
			if rt := deleteRemoteTarget.Get(); rt.FullName != "" {
				ui.Checkbox(deleteAlsoRemote, st.Locale.R("branches.deleteDialog.alsoDeleteRemoteTarget", i18n.P("remote", rt.FullName)))
			}
		})
		ui.Show(deleteForce, func() {
			ui.Text(st.Locale.TR("branches.deleteDialog.forceDeleteWarning")).
				Style(kit.MutedSmall, s.TextColor(s.Palette.Warning))
		})
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { deleteOpen.Set(false) })
			ui.PrimaryButton(func() string {
				if deleteForce.Get() {
					return st.Locale.R("branches.deleteDialog.forceDeleteConfirm")
				}
				return st.Locale.R("branches.delete")
			}).Style(
				s.Background(s.Palette.Danger),
				s.TextColor(s.Palette.AccentText),
				s.Hover(s.Background(s.Palette.Danger.Alpha(0.88))),
			).OnClick(func() {
				target := deleteTarget.Peek()
				force := deleteForce.Peek()
				alsoRemote := deleteAlsoRemote.Peek()
				rt := deleteRemoteTarget.Peek()
				deleteOpen.Set(false)
				var remotePtr *remoteBranchTarget
				if alsoRemote && rt.FullName != "" {
					cp := rt
					remotePtr = &cp
				}
				deleteBranch(st, target, force, remotePtr)
			})
		})
	})

	renderBranchLeaf := func(b domain.BranchInfo, depth int) {
		leafName := b.Name
		if idx := strings.LastIndex(b.Name, "/"); idx >= 0 && depth > 0 {
			leafName = b.Name[idx+1:]
		}
		padLeft := float32(10 + depth*12)

		row := ui.Row().Style(
			s.Padding(4, 8, 4, padLeft),
			s.Gap(6),
			s.Align(s.Center),
			s.Radius(6),
			s.Dynamic(func() s.Attr {
				if rs.SelectedBranchName.Get() == b.Name {
					return s.Background(s.Palette.Selection)
				}
				return s.Attr{}
			}),
			s.Hover(s.Background(s.Palette.SurfaceHover)),
		)
		row.Children(func() {
			svg := icons.Branch
			col := s.Palette.TextMuted
			if b.IsCurrent {
				col = s.Palette.Accent
			} else if b.Kind == domain.BranchKindRemote {
				svg = icons.Globe
			}
			ui.Icon(svg).Style(s.Width(13), s.Height(13), s.TextColor(col))
			ui.Text(leafName).Style(
				s.FontSize(12),
				s.SingleLine(true),
				s.Grow(1),
				s.When(b.IsCurrent, s.FontWeight(s.Semibold), s.TextColor(s.Palette.Accent)),
			).Tooltip(b.Name)
			if b.Ahead > 0 || b.Behind > 0 {
				ui.Text(fmt.Sprintf("↑%d ↓%d", b.Ahead, b.Behind)).Style(
					s.Font(theme.DefaultMonoFamily),
					s.FontSize(10),
					s.TextColor(s.Palette.TextMuted),
				)
			}
		}).OnPointer(func(e ui.PointerEvent) {
			if e.Kind == ui.PointerPress && e.Button == 0 {
				rs.SelectedBranchName.Set(b.Name)
				if e.Clicks >= 2 {
					if e.Clicks == 2 && !b.IsCurrent {
						checkoutBranchGuarded(st, rs, b)
					}
					return
				}
				if b.LastCommitSHA != "" {
					if ws := st.ActiveWorkspace.Peek(); ws != nil {
						rs.ActiveTab.Set(state.TabHistory)
						st.LocateCommit(ws.ID, rs.RepoID, b.LastCommitSHA)
					}
				}
			}
		}).ContextMenu(func(m *ui.Menu) {
			if !b.IsCurrent {
				m.Item(st.Locale.T("commits.inspect.compareCurrent")).OnClick(func() {
					ref := "refs/heads/" + b.Name
					if b.Kind == domain.BranchKindRemote {
						ref = "refs/remotes/" + b.Name
					}
					rs.OpenComparison(ref, "HEAD", true)
				})
				m.Item(st.Locale.T("branches.menu.checkout")).OnClick(func() { checkoutBranchGuarded(st, rs, b) })
				m.Item(st.Locale.T("branches.menu.mergeIntoCurrent") + "…").OnClick(func() { mergeBranchWithPreview(st, b.Name) })
				m.Item(st.Locale.T("branches.menu.rebaseCurrentOntoThis")).OnClick(func() { rebaseOnto(st, b.Name) })
				m.Item(st.Locale.T("branches.menu.interactiveRebase") + "…").OnClick(func() { rebase.OpenInteractiveRebase(st, b.Name) })
			}
			m.Item(st.Locale.T("app.workbench.viewCommit")).OnClick(func() {
				if ws := st.ActiveWorkspace.Peek(); ws != nil && b.LastCommitSHA != "" {
					rs.ActiveTab.Set(state.TabHistory)
					st.LocateCommit(ws.ID, rs.RepoID, b.LastCommitSHA)
				}
			})
			m.Separator()
			m.Item(st.Locale.T("branches.menu.new")).OnClick(func() {
				newFromSHA.Set(b.LastCommitSHA)
				newBranchOpen.Set(true)
			})
			if b.Kind == domain.BranchKindLocal {
				m.Item(st.Locale.T("branches.menu.rename")).OnClick(func() {
					renameOld.Set(b.Name)
					renameNew.Set(b.Name)
					renameOpen.Set(true)
				})
				m.Item(st.Locale.T("branches.menu.tracking")).OnClick(func() {
					upstreamBranch.Set(b.Name)
					if b.Upstream != nil {
						upstreamRef.Set(*b.Upstream)
					} else {
						upstreamRef.Set("")
					}
					upstreamOpen.Set(true)
				})
			}
			if !b.IsCurrent {
				m.Separator()
				m.Item(st.Locale.T("branches.delete") + "…").Danger().OnClick(func() {
					if b.Kind == domain.BranchKindRemote {
						st.OpenConfirm(
							st.Locale.T("branches.deleteRemote.title"),
							st.Locale.T("branches.deleteRemote.description", i18n.P("name", b.Name)),
							st.Locale.T("branches.delete"),
							true,
							func() {
								deleteBranch(st, b, false, nil)
							},
						)
						return
					}
					rt, ok := resolveCorrespondingRemoteBranch(b, rs.Branches.Peek(), rs.Remotes.Peek())
					if !ok {
						rt = remoteBranchTarget{}
					}
					deleteTarget.Set(b)
					deleteForce.Set(false)
					deleteAlsoRemote.Set(false)
					deleteRemoteTarget.Set(rt)
					deleteOpen.Set(true)
				})
			}
		})
	}

	var renderTreeNode func(kind string, node *branchFolderNode, depth int)
	renderTreeNode = func(kind string, node *branchFolderNode, depth int) {
		for _, folder := range node.folders {
			folderCopy := folder
			key := kind + ":" + folderCopy.fullPath
			padLeft := float32(8 + depth*12)
			ui.Dynamic(func() {
				collapsed := folderCollapsed.Get()[key]
				ui.Row().Style(
					s.Padding(3, 8, 3, padLeft),
					s.Gap(5),
					s.Align(s.Center),
					s.Radius(6),
					s.Hover(s.Background(s.Palette.SurfaceHover)),
				).Children(func() {
					chev := icons.ChevronDown
					if collapsed {
						chev = icons.ChevronRight
					}
					ui.Icon(chev).Style(s.Width(11), s.Height(11), s.TextColor(s.Palette.TextMuted))
					ui.Icon(icons.Folder).Style(s.Width(12), s.Height(12), s.TextColor(s.Palette.TextMuted))
					ui.Text(folderCopy.name).Style(s.FontSize(12), s.TextColor(s.Palette.TextMuted), s.SingleLine(true))
				}).OnClick(func() {
					next := make(map[string]bool)
					for k, v := range folderCollapsed.Peek() {
						next[k] = v
					}
					next[key] = !collapsed
					folderCollapsed.Set(next)
				})
				if !collapsed {
					renderTreeNode(kind, folderCopy, depth+1)
				}
			})
		}
		for _, leaf := range node.leaves {
			renderBranchLeaf(leaf, depth)
		}
	}

	ui.Dynamic(func() {
		all := rs.Branches.Get()
		var local, remote []domain.BranchInfo
		for _, b := range all {
			if b.Kind == domain.BranchKindRemote {
				remote = append(remote, b)
			} else {
				local = append(local, b)
			}
		}

		// Local group
		kit.DisclosureHeader(st.Locale.TR("branches.list.localGroup"), localOpen, func() int { return len(local) }, nil)
		ui.Show(localOpen, func() {
			if len(local) == 0 {
				ui.Text(st.Locale.TR("branches.list.empty")).Style(kit.MutedSmall, s.Padding(2, 16))
				return
			}
			renderTreeNode("local", buildBranchTree(local), 1)
		})

		// Remote group
		kit.DisclosureHeader(st.Locale.TR("commits.sync.remote"), remoteOpen, func() int { return len(remote) }, nil)
		ui.Show(remoteOpen, func() {
			if len(remote) == 0 {
				ui.Text(st.Locale.TR("branches.list.emptyRemote")).Style(kit.MutedSmall, s.Padding(2, 16))
				return
			}
			renderTreeNode("remote", buildBranchTree(remote), 1)
		})
	})
}

// BranchPickerPopover renders a searchable 260px local branch switcher popover anchored to a header pill button.
func BranchPickerPopover(st *state.AppState, rs *state.RepoUIState) {
	open := ui.NewSignal(false)
	query := ui.NewSignal("")

	anchorLabel := func() string {
		for _, b := range rs.Branches.Get() {
			if b.IsCurrent {
				return b.Name
			}
		}
		wc := rs.WorkingCopy.Get()
		if wc.Branch != "" {
			return wc.Branch
		}
		return st.Locale.R("branches.detachedHead")
	}

	anchor := ui.Button("").Style(
		s.Height(28),
		s.Padding(0, 10),
		s.Gap(6),
		s.Align(s.Center),
		s.Radius(6),
		s.Background(s.Palette.Surface),
		s.BorderWidth(1),
		s.BorderColor(s.Palette.Border),
	).Children(func() {
		icons.Render(icons.Branch, 13)
		ui.Text(anchorLabel).Style(s.FontSize(12), s.FontWeight(s.Medium), s.SingleLine(true), s.MaxWidth(160))
		icons.Render(icons.ChevronDown, 12)
	}).OnClick(func() {
		query.Set("")
		open.Update(func(v bool) bool { return !v })
	})

	ui.Popover(anchor, open, func(panel ui.Element) {
		panel.Style(s.Width(260), s.Padding(8), s.Gap(6), s.Radius(10))
		ui.SearchField(query).Placeholder(st.Locale.TR("branches.picker.placeholder")).Style(s.Width(s.Fill))

		filtered := ui.NewMemoFunc(func() []domain.BranchInfo {
			q := strings.ToLower(strings.TrimSpace(query.Get()))
			var out []domain.BranchInfo
			for _, b := range rs.Branches.Get() {
				if b.Kind != domain.BranchKindLocal {
					continue
				}
				if q == "" || strings.Contains(strings.ToLower(b.Name), q) {
					out = append(out, b)
				}
			}
			return out
		}, nil)

		selected := ui.NewSignal("")
		ui.List(filtered, func(b domain.BranchInfo) string { return b.Name }, func(b domain.BranchInfo, r ui.ListRow) {
			ui.Row().Style(s.Padding(4, 8), s.Gap(6), s.Align(s.Center), s.Width(s.Fill)).Children(func() {
				if b.IsCurrent {
					ui.Icon(icons.Check).Style(s.Width(12), s.Height(12), s.TextColor(s.Palette.Accent))
				} else {
					ui.Box().Style(s.Width(12))
				}
				ui.Text(b.Name).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1), s.When(b.IsCurrent, s.FontWeight(s.Semibold)))
				if b.Ahead > 0 || b.Behind > 0 {
					ui.Text(fmt.Sprintf("↑%d ↓%d", b.Ahead, b.Behind)).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted))
				}
			}).OnClick(func() {
				open.Set(false)
				if !b.IsCurrent {
					checkoutBranchGuarded(st, rs, b)
				}
			})
		}).Select(selected).OnActivate(func(b domain.BranchInfo) {
			open.Set(false)
			if !b.IsCurrent {
				checkoutBranchGuarded(st, rs, b)
			}
		}).RowHeight(28).Style(s.Height(200), s.Width(s.Fill))
	})
}

func checkoutBranchGuarded(st *state.AppState, rs *state.RepoUIState, b domain.BranchInfo) {
	if rs != nil && rs.ChangeCount() > 0 {
		cnt := rs.ChangeCount()
		descKey := "branches.switch.dirtyDescription_other"
		if cnt == 1 {
			descKey = "branches.switch.dirtyDescription_one"
		}
		st.OpenConfirm(
			st.Locale.T("branches.switch.dirtyTitle", i18n.P("name", b.Name)),
			st.Locale.T(descKey, i18n.P("count", cnt)),
			st.Locale.T("branches.menu.checkout"),
			false,
			func() {
				checkoutBranch(st, b)
			},
		)
		return
	}
	checkoutBranch(st, b)
}

func checkoutBranch(st *state.AppState, b domain.BranchInfo) {
	ws := st.ActiveWorkspace.Peek()
	repo := st.ActiveRepo()
	if st.Ctx == nil || ws == nil || repo == nil {
		return
	}
	state.RunTask(st, "branch-co", func(ctx context.Context) (struct{}, error) {
		if b.Kind == domain.BranchKindRemote {
			_, err := st.Ctx.CheckoutRemoteBranch(ctx, ws.ID, repo.ID, b.Name)
			return struct{}{}, err
		}
		return struct{}{}, st.Ctx.CheckoutBranch(ctx, ws.ID, repo.ID, b.Name, false)
	}, func(_ struct{}, err error) {
		if err != nil {
			st.ShowError(err)
			return
		}
		st.StatusText.Set(st.Locale.T("branches.checkout.success", i18n.P("name", b.Name)))
		st.RefreshActiveRepo()
	})
}

func mergeBranchWithPreview(st *state.AppState, branch string) {
	ws := st.ActiveWorkspace.Peek()
	repo := st.ActiveRepo()
	if st.Ctx == nil || ws == nil || repo == nil {
		return
	}
	state.RunTask(st, "merge-preview", func(ctx context.Context) (gitcli.MergePreviewResult, error) {
		return st.Ctx.MergePreview(ctx, ws.ID, repo.ID, branch)
	}, func(prev gitcli.MergePreviewResult, err error) {
		if err != nil {
			st.ShowError(err)
			return
		}
		curBranch := ""
		for _, br := range st.RepoState(repo.ID).Branches.Peek() {
			if br.IsCurrent {
				curBranch = br.Name
				break
			}
		}
		msg := st.Locale.T("branches.merge.description", i18n.P("name", branch), i18n.P("current", curBranch))
		if prev.Kind == gitcli.MergeKindConflicts {
			conflictKey := "branches.merge.mayConflict_other"
			if len(prev.Conflicts) == 1 {
				conflictKey = "branches.merge.mayConflict_one"
			}
			msg = st.Locale.T(conflictKey, i18n.P("count", len(prev.Conflicts)))
		}
		st.OpenConfirm(st.Locale.T("branches.merge.title"), msg, st.Locale.T("branches.merge.confirm"), prev.Kind == gitcli.MergeKindConflicts, func() {
			state.RunTask(st, "merge-exec", func(ctx context.Context) (gitcli.MergeResult, error) {
				return st.Ctx.MergeBranch(ctx, ws.ID, repo.ID, branch, false)
			}, func(res gitcli.MergeResult, mErr error) {
				if mErr != nil {
					st.ShowError(mErr)
				}
				st.RefreshActiveRepo()
				if res.Kind == gitcli.MergeKindConflicts {
					ui.Current().Toast(st.Locale.T("branches.merge.withConflicts",
						i18n.P("name", branch),
						i18n.P("n", len(prev.Conflicts)),
						i18n.P("files", strings.Join(prev.Conflicts, ", ")),
					))
				}
			})
		})
	})
}

func rebaseOnto(st *state.AppState, upstream string) {
	ws := st.ActiveWorkspace.Peek()
	repo := st.ActiveRepo()
	if st.Ctx == nil || ws == nil || repo == nil {
		return
	}
	state.RunTask(st, "rebase-onto", func(ctx context.Context) (bool, error) {
		return st.Ctx.RebaseBranch(ctx, ws.ID, repo.ID, upstream)
	}, func(paused bool, err error) {
		if err != nil {
			st.ShowError(err)
		}
		st.RefreshActiveRepo()
		if paused {
			ui.Current().Toast(st.Locale.T("branches.rebase.hitConflictsPlain"))
		}
	})
}

type remoteBranchTarget struct {
	FullName   string
	Remote     string
	BranchName string
}

type deleteBranchOutcome struct {
	localDeleted  bool
	remoteDeleted bool
}

func splitRemoteBranch(fullName string, remotes []gitcli.RemoteInfo) (remote, branch string, ok bool) {
	bestRemote := ""
	for _, r := range remotes {
		if r.Name == "" {
			continue
		}
		prefix := r.Name + "/"
		if strings.HasPrefix(fullName, prefix) && len(fullName) > len(prefix) && len(r.Name) > len(bestRemote) {
			bestRemote = r.Name
		}
	}
	if bestRemote != "" {
		return bestRemote, strings.TrimPrefix(fullName, bestRemote+"/"), true
	}
	rem, br, cutOK := strings.Cut(fullName, "/")
	if !cutOK || rem == "" || br == "" {
		return "", "", false
	}
	return rem, br, true
}

func resolveCorrespondingRemoteBranch(local domain.BranchInfo, allBranches []domain.BranchInfo, remotes []gitcli.RemoteInfo) (remoteBranchTarget, bool) {
	remoteRefs := make(map[string]struct{})
	var remoteList []domain.BranchInfo
	for _, b := range allBranches {
		if b.Kind == domain.BranchKindRemote {
			remoteRefs[b.Name] = struct{}{}
			remoteList = append(remoteList, b)
		}
	}
	if local.Upstream != nil {
		up := strings.TrimSpace(*local.Upstream)
		if _, exists := remoteRefs[up]; exists {
			if rem, br, ok := splitRemoteBranch(up, remotes); ok {
				return remoteBranchTarget{FullName: up, Remote: rem, BranchName: br}, true
			}
		}
	}
	var candidates []remoteBranchTarget
	for _, rb := range remoteList {
		rem, br, ok := splitRemoteBranch(rb.Name, remotes)
		if !ok || br != local.Name {
			continue
		}
		cand := remoteBranchTarget{FullName: rb.Name, Remote: rem, BranchName: br}
		if rem == "origin" {
			return cand, true
		}
		candidates = append(candidates, cand)
	}
	if len(candidates) == 1 {
		return candidates[0], true
	}
	return remoteBranchTarget{}, false
}

func isBranchNotMergedError(err error) bool {
	var appErr *domain.AppError
	return errors.As(err, &appErr) && appErr.Code == errcodes.GitBranchDeleteNotMerged
}

func deleteBranch(st *state.AppState, b domain.BranchInfo, force bool, alsoRemote *remoteBranchTarget) {
	ws := st.ActiveWorkspace.Peek()
	repo := st.ActiveRepo()
	if st.Ctx == nil || ws == nil || repo == nil {
		return
	}
	deleteBranchForRepo(st, ws.ID, repo.ID, b, force, alsoRemote)
}

func deleteBranchForRepo(st *state.AppState, wsID, repoID string, b domain.BranchInfo, force bool, alsoRemote *remoteBranchTarget) {
	if st.Ctx == nil || wsID == "" || repoID == "" {
		return
	}
	var remoteCopy *remoteBranchTarget
	if alsoRemote != nil && alsoRemote.FullName != "" {
		cp := *alsoRemote
		remoteCopy = &cp
	}
	remotes := st.RepoState(repoID).Remotes.Peek()

	state.RunTask(st, "branch-del", func(ctx context.Context) (deleteBranchOutcome, error) {
		var out deleteBranchOutcome
		if b.Kind == domain.BranchKindRemote {
			remoteName, branchName, ok := splitRemoteBranch(b.Name, remotes)
			if !ok {
				return out, domain.NewProtocolErrorWith(
					errcodes.GitCannotResolveRef,
					b.Name,
					domain.ErrorParam{Key: "ref", Value: b.Name},
					domain.ErrorParam{Key: "error", Value: b.Name},
				)
			}
			if err := st.Ctx.DeleteRemoteBranch(ctx, wsID, repoID, remoteName, branchName, st.HandleAskPass); err != nil {
				return out, err
			}
			out.remoteDeleted = true
			return out, nil
		}
		if err := st.Ctx.DeleteBranch(ctx, wsID, repoID, b.Name, force); err != nil {
			return out, err
		}
		out.localDeleted = true
		if remoteCopy != nil && remoteCopy.Remote != "" && remoteCopy.BranchName != "" {
			if err := st.Ctx.DeleteRemoteBranch(ctx, wsID, repoID, remoteCopy.Remote, remoteCopy.BranchName, st.HandleAskPass); err != nil {
				return out, err
			}
			out.remoteDeleted = true
		}
		return out, nil
	}, func(out deleteBranchOutcome, err error) {
		if b.Kind == domain.BranchKindRemote {
			if err != nil {
				st.ShowError(err)
			} else if out.remoteDeleted {
				st.StatusText.Set(st.Locale.T("branches.deleteRemote.deleted", i18n.P("name", b.Name)))
			}
			st.RefreshActiveRepo()
			return
		}
		if err != nil {
			if !force && !out.localDeleted && isBranchNotMergedError(err) {
				msg := st.Locale.T("branches.deleteDialog.unmergedMessage", i18n.P("name", b.Name))
				if remoteCopy != nil {
					msg = st.Locale.T("branches.deleteDialog.unmergedMessageWithRemote",
						i18n.P("name", b.Name),
						i18n.P("remote", remoteCopy.FullName),
					)
				}
				st.OpenConfirm(
					st.Locale.T("branches.deleteDialog.unmergedTitle"),
					msg,
					st.Locale.T("branches.deleteDialog.forceDeleteConfirm"),
					true,
					func() {
						deleteBranchForRepo(st, wsID, repoID, b, true, remoteCopy)
					},
				)
				return
			}
			if out.localDeleted {
				msg := st.Locale.T("branches.deleteDialog.deletedLocalRemoteFailed",
					i18n.P("name", b.Name),
					i18n.P("error", st.Locale.TranslateError(err)),
				)
				st.ErrorBanner.Set(msg)
				st.StatusText.Set(msg)
			} else {
				st.ShowError(err)
			}
			st.RefreshActiveRepo()
			return
		}
		if out.remoteDeleted {
			st.StatusText.Set(st.Locale.T("branches.deleteDialog.deletedWithRemote", i18n.P("name", b.Name)))
		} else {
			st.StatusText.Set(st.Locale.T("branches.deleteDialog.deleted", i18n.P("name", b.Name)))
		}
		st.RefreshActiveRepo()
	})
}
