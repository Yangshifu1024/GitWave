package history

import (
	"context"
	"fmt"
	"strings"
	"time"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/ai"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/rebase"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

var laneColors = []s.Color{
	s.Hex("#3E63DD"), // indigo
	s.Hex("#008573"), // teal
	s.Hex("#AB6400"), // amber
	s.Hex("#CB1D63"), // crimson
	s.Hex("#6550B9"), // violet
	s.Hex("#107D98"), // cyan
	s.Hex("#E5484D"), // red
	s.Hex("#30A46C"), // green
}

func laneColor(lane uint32) s.Color {
	return laneColors[int(lane)%len(laneColors)]
}

// GraphItem pairs a commit summary with its memoized lane routing art.
type GraphItem struct {
	Index  int
	Commit domain.CommitSummary
	Art    domain.RowArt
	IsHead bool
}

// BuildGraphItems combines commits with rs.GraphRows computed once per page update.
func BuildGraphItems(commits []domain.CommitSummary, art []domain.RowArt, headSHA string) []GraphItem {
	out := make([]GraphItem, len(commits))
	for i, c := range commits {
		var rowArt domain.RowArt
		if i < len(art) {
			rowArt = art[i]
		}
		out[i] = GraphItem{
			Index:  i,
			Commit: c,
			Art:    rowArt,
			IsHead: c.SHA != "" && c.SHA == headSHA,
		}
	}
	return out
}

const (
	graphMinWidth         float32 = 72
	graphDefaultMaxWidth  float32 = 240
	graphMinMaxWidth      float32 = 120
	graphMaxViewportRatio float32 = 0.22
	graphDefaultPitch     float32 = 16
	graphMinPitch         float32 = 7
	graphDefaultPad       float32 = 12
	graphCompactPad       float32 = 8
	graphBasePadExtra     float32 = 16
)

type graphMetrics struct {
	padX         float32
	pitch        float32
	strokeW      float32
	mergeStrokeW float32
	nodeRadius   float32
	haloRadius   float32
	haloStrokeW  float32
}

func (m graphMetrics) laneX(baseX float32, lane uint32) float32 {
	return baseX + m.padX + float32(lane)*m.pitch
}

func maxGraphWidth(viewportW float32) float32 {
	if viewportW <= 0 {
		return graphDefaultMaxWidth
	}
	w := float32(int(viewportW * graphMaxViewportRatio))
	if w < graphMinMaxWidth {
		return graphMinMaxWidth
	}
	if w > graphDefaultMaxWidth {
		return graphDefaultMaxWidth
	}
	return w
}

func safeViewportWidth(fn func() float32) float32 {
	if fn == nil {
		return 0
	}
	return fn()
}

// GraphColumnWidthForViewport computes a single globally consistent width for all rows in the table
// based on MaxGraphLane and viewport width so Commit / Message / Refs / Author / Time columns always stay aligned.
func GraphColumnWidthForViewport(rs *state.RepoUIState, viewportW float32) float32 {
	maxL := 0
	if rs != nil && rs.MaxGraphLane != nil {
		maxL = rs.MaxGraphLane.Get()
	}
	w := float32(maxL+1)*graphDefaultPitch + graphBasePadExtra
	if w < graphMinWidth {
		w = graphMinWidth
	}
	if maxW := maxGraphWidth(viewportW); w > maxW {
		w = maxW
	}
	return w
}

// GraphColumnWidth computes a single globally consistent width for all rows in the table
// based on MaxGraphLane so Commit / Message / Refs / Author / Time columns always stay aligned.
func GraphColumnWidth(rs *state.RepoUIState) float32 {
	return GraphColumnWidthForViewport(rs, 0)
}

func computeGraphMetrics(cellW float32, maxLane int) graphMetrics {
	padX := graphDefaultPad
	pitch := graphDefaultPitch

	if maxLane > 0 && cellW > 0 {
		maxSpan := cellW - 2*graphDefaultPad
		if float32(maxLane)*graphDefaultPitch > maxSpan {
			compactSpan := cellW - 2*graphCompactPad
			if compactSpan < 0 {
				compactSpan = 0
			}
			pitch = compactSpan / float32(maxLane)
			if pitch < graphMinPitch {
				pitch = graphMinPitch
			} else if pitch > graphDefaultPitch {
				pitch = graphDefaultPitch
			}
			remainingPad := (cellW - float32(maxLane)*pitch) / 2
			padX = remainingPad
			if padX < graphCompactPad {
				padX = graphCompactPad
			} else if padX > graphDefaultPad {
				padX = graphDefaultPad
			}
		}
	}

	ratio := (pitch - graphMinPitch) / (graphDefaultPitch - graphMinPitch)
	if ratio < 0 {
		ratio = 0
	} else if ratio > 1 {
		ratio = 1
	}

	return graphMetrics{
		padX:         padX,
		pitch:        pitch,
		strokeW:      1.25 + 0.50*ratio,
		mergeStrokeW: 1.30 + 0.50*ratio,
		nodeRadius:   2.60 + 1.40*ratio,
		haloRadius:   4.60 + 1.90*ratio,
		haloStrokeW:  1.20 + 0.30*ratio,
	}
}

func rowMaxLane(rs *state.RepoUIState, it GraphItem) int {
	maxL := int(it.Commit.Lane)
	for _, lane := range it.Art.Through {
		if int(lane) > maxL {
			maxL = int(lane)
		}
	}
	for _, lane := range it.Art.Incoming {
		if int(lane) > maxL {
			maxL = int(lane)
		}
	}
	for _, lane := range it.Art.Outgoing {
		if int(lane) > maxL {
			maxL = int(lane)
		}
	}
	// Use Peek inside Draw to avoid untracked signal reads during painting.
	if rs != nil && rs.MaxGraphLane != nil {
		if globalMax := rs.MaxGraphLane.Peek(); globalMax > maxL {
			maxL = globalMax
		}
	}
	return maxL
}

// ColumnVisibility decides responsive column visibility across legacy breakpoints:
// >=875: all 6 cols; >=675: hide Author; >=485: hide Author+Time; <485: Graph/Commit/Message.
func ColumnVisibility(viewportW float32) (showRefs, showAuthor, showTime bool) {
	if viewportW <= 0 {
		return true, true, true
	}
	return viewportW >= 485, viewportW >= 875, viewportW >= 675
}

// RenderGraphHeader paints the synchronized column header row.
func RenderGraphHeader(st *state.AppState, rs *state.RepoUIState, viewportWidth func() float32) {
	ui.Row().Style(
		s.Padding(0, 8),
		s.Gap(8),
		s.Height(26),
		s.Align(s.Center),
		s.Width(s.Fill),
		s.Background(s.Palette.Surface),
		kit.BorderBottom,
	).Children(func() {
		ui.Box().Style(s.Width(3), s.NoShrink(true)) // match 3px left accent strip
		ui.Text(st.Locale.TR("app.historyColumns.graph")).Style(kit.MutedSmall, s.FontWeight(s.Semibold), s.SingleLine(true), s.NoShrink(true), s.Dynamic(func() s.Attr {
			return s.Width(GraphColumnWidthForViewport(rs, safeViewportWidth(viewportWidth)))
		}))
		ui.Text(st.Locale.TR("app.historyColumns.commit")).Style(kit.MutedSmall, s.FontWeight(s.Semibold), s.SingleLine(true), s.NoShrink(true), s.Width(68))
		ui.Text(st.Locale.TR("app.historyColumns.message")).Style(kit.MutedSmall, s.FontWeight(s.Semibold), s.Grow(1))
		ui.Show(func() bool { r, _, _ := ColumnVisibility(safeViewportWidth(viewportWidth)); return r }, func() {
			ui.Text(st.Locale.TR("app.historyColumns.refs")).Style(kit.MutedSmall, s.FontWeight(s.Semibold), s.Width(140))
		})
		ui.Show(func() bool { _, a, _ := ColumnVisibility(safeViewportWidth(viewportWidth)); return a }, func() {
			ui.Text(st.Locale.TR("app.historyColumns.author")).Style(kit.MutedSmall, s.FontWeight(s.Semibold), s.Width(115))
		})
		ui.Show(func() bool { _, _, t := ColumnVisibility(safeViewportWidth(viewportWidth)); return t }, func() {
			ui.Text(st.Locale.TR("app.historyColumns.time")).Style(kit.MutedSmall, s.FontWeight(s.Semibold), s.Width(96), s.TextAlign(s.End))
		})
	})
}

// RenderGraphCell paints the commit lane rails, Bezier connectors, and node using global GraphColumnWidth.
func RenderGraphCell(rs *state.RepoUIState, it GraphItem) {
	renderGraphCell(rs, it, nil)
}

func renderGraphCell(rs *state.RepoUIState, it GraphItem, viewportWidth func() float32) {
	box := ui.Box().Style(
		s.Height(29),
		s.NoShrink(true),
		s.Overflow(s.Clip),
		s.Dynamic(func() s.Attr {
			return s.Width(GraphColumnWidthForViewport(rs, safeViewportWidth(viewportWidth)))
		}),
	)
	box.Draw(func(p *ui.Painter, r ui.Rect) {
		m := computeGraphMetrics(r.W, rowMaxLane(rs, it))
		cy := r.Y + r.H/2
		nodeX := m.laneX(r.X, it.Commit.Lane)
		col := laneColor(it.Commit.Lane)

		p.Clip(r, 0, func() {
			for _, lane := range it.Art.Through {
				x := m.laneX(r.X, lane)
				if x > r.X+r.W+m.strokeW {
					continue
				}
				p.Line(x, r.Y, x, r.Y+r.H, m.strokeW, laneColor(lane))
			}
			for _, lane := range it.Art.Incoming {
				fx := m.laneX(r.X, lane)
				path := &ui.Path{}
				path.MoveTo(fx, r.Y)
				path.CubeTo(fx, r.Y+r.H*0.28, nodeX, r.Y+r.H*0.28, nodeX, cy)
				p.StrokePath(path, m.strokeW, laneColor(lane))
			}
			for _, lane := range it.Art.Outgoing {
				tx := m.laneX(r.X, lane)
				path := &ui.Path{}
				path.MoveTo(nodeX, cy)
				path.CubeTo(nodeX, r.Y+r.H*0.72, tx, r.Y+r.H*0.72, tx, r.Y+r.H)
				p.StrokePath(path, m.strokeW, laneColor(lane))
			}
			if len(it.Commit.Parents) > 0 {
				p.Line(nodeX, cy, nodeX, r.Y+r.H, m.strokeW, col)
			}

			nodePath := (&ui.Path{}).Circle(nodeX, cy, m.nodeRadius)
			if len(it.Commit.Parents) > 1 {
				p.FillPath(nodePath, s.Palette.Background)
				p.StrokePath(nodePath, m.mergeStrokeW, col)
			} else {
				p.FillPath(nodePath, col)
			}
			if it.IsHead {
				halo := (&ui.Path{}).Circle(nodeX, cy, m.haloRadius)
				p.StrokePath(halo, m.haloStrokeW, col)
			}
		})
	})
	if rs != nil && rs.MaxGraphLane != nil {
		initialized := false
		ui.Watch(func() int { return rs.MaxGraphLane.Get() }, func(cur, prev int) {
			if !initialized {
				initialized = true
				return
			}
			if cur != prev {
				box.Repaint()
			}
		})
	}
}

// RenderGraphRow renders a single commit row with responsive columns, search dimming, fixup badge,
// dedicated Refs column, localized relative time, and the 10-item ContextMenu.
func RenderGraphRow(st *state.AppState, rs *state.RepoUIState, it GraphItem, viewportWidth func() float32) {
	c := it.Commit
	short := c.SHA
	if len(short) > 8 {
		short = short[:8]
	}

	prefixBadge, cleanSubject := splitFixupPrefix(c.MessageSummary)
	now := time.Now()

	ui.Row().Style(
		s.Padding(0, 8),
		s.Gap(8),
		s.Height(29),
		s.Align(s.Center),
		s.Width(s.Fill),
		s.Dynamic(func() s.Attr {
			matchedMap := rs.HistorySearchMatched.Get()
			dimmed := len(matchedMap) > 0 && !matchedMap[c.SHA]
			selected := rs.SelectedCommit.Get() == c.SHA
			if view := rs.Inspection.Get(); view != nil && view.FilePath == "" {
				selected = view.Base == c.SHA || view.Target == c.SHA
			}
			attr := s.Attr{}
			if selected {
				attr = s.Background(s.Palette.Selection)
			}
			if dimmed {
				attr = s.Of(attr, s.Opacity(0.45))
			}
			return attr
		}),
		s.Hover(s.Background(s.Palette.SurfaceHover)),
	).Children(func() {
		// 3px accent strip for HEAD or active search match
		ui.Box().Style(
			s.Width(3),
			s.Height(20),
			s.Radius(2),
			s.NoShrink(true),
			s.Dynamic(func() s.Attr {
				matchedMap := rs.HistorySearchMatched.Get()
				if matchedMap[c.SHA] {
					return s.Background(s.Palette.Warning)
				}
				if it.IsHead {
					return s.Background(s.Palette.Accent)
				}
				return s.Background(s.Transparent)
			}),
		)

		renderGraphCell(rs, it, viewportWidth)

		// 8-char Commit SHA
		ui.Text(short).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted), s.SingleLine(true), s.NoShrink(true), s.Width(68))

		// Message (+ optional fixup!/squash! badge)
		ui.Row().Style(s.Gap(6), s.Align(s.Center), s.Grow(1)).Children(func() {
			if prefixBadge != "" {
				ui.Badge(prefixBadge).Style(s.FontSize(10))
			}
			ui.Text(cleanSubject).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1)).Tooltip(c.MessageSummary)
		})

		// Dedicated Refs column
		ui.Show(func() bool { r, _, _ := ColumnVisibility(safeViewportWidth(viewportWidth)); return r }, func() {
			collapsed := collapseCommitRefs(c.Refs)
			ui.Row().Style(s.Width(140), s.Gap(4), s.Align(s.Center), s.Overflow(s.Clip)).Children(func() {
				limit := len(collapsed)
				if limit > 2 {
					limit = 2
				}
				for _, ref := range collapsed[:limit] {
					bg := s.Palette.SurfaceHover
					fg := s.Palette.Text
					svg := icons.Branch
					switch ref.Kind {
					case domain.CommitRefLocalBranch:
						bg = s.Palette.Accent
						fg = s.Palette.AccentText
					case domain.CommitRefTag:
						svg = icons.Tag
					}
					ui.Row().Style(
						s.Padding(1, 5),
						s.Gap(3),
						s.Radius(4),
						s.Align(s.Center),
						s.Background(bg),
						s.TextColor(fg),
					).Children(func() {
						ui.Icon(svg).Style(s.Width(10), s.Height(10), s.NoShrink(true))
						ui.Text(ref.Name).Style(s.FontSize(10), s.FontWeight(s.Semibold), s.SingleLine(true))
					}).Tooltip(ref.Tooltip)
				}
				if len(collapsed) > 2 {
					tips := make([]string, 0, len(collapsed))
					for _, ref := range collapsed {
						tips = append(tips, ref.Tooltip)
					}
					ui.Row().Style(
						s.Padding(1, 5),
						s.Radius(4),
						s.Align(s.Center),
						s.NoShrink(true),
						s.Background(s.Palette.SurfaceHover),
						s.TextColor(s.Palette.TextMuted),
					).Children(func() {
						ui.Text(fmt.Sprintf("+%d", len(collapsed)-2)).Style(s.FontSize(10), s.FontWeight(s.Semibold), s.SingleLine(true))
					}).Tooltip(strings.Join(tips, " · "))
				}
			})
		})

		// Author column
		ui.Show(func() bool { _, a, _ := ColumnVisibility(safeViewportWidth(viewportWidth)); return a }, func() {
			ui.Text(c.Author).Style(kit.MutedSmall, s.Width(115), s.SingleLine(true))
		})

		// Relative Time column
		ui.Show(func() bool { _, _, t := ColumnVisibility(safeViewportWidth(viewportWidth)); return t }, func() {
			ui.Text(func() string {
				return app.FormatRelativeTime(c.Time, now, st.Locale.Locale.Get())
			}).Style(kit.MutedSmall, s.Width(96), s.TextAlign(s.End), s.SingleLine(true)).
				Tooltip(st.FormatUnixTimestamp(c.Time))
		})
	}).OnClick(func() {
		if ws := st.ActiveWorkspace.Peek(); ws != nil {
			if ui.Current().Modifiers()&(ui.Cmd|ui.Ctrl) != 0 {
				first := rs.SelectedCommit.Peek()
				for i, other := range rs.Commits.Peek() {
					if other.SHA == first && first != c.SHA {
						if i < it.Index {
							rs.OpenComparison(c.SHA, first, false)
						} else {
							rs.OpenComparison(first, c.SHA, false)
						}
						return
					}
				}
			}
			rs.DetailMode.Set(state.DetailDiff)
			st.SelectCommit(ws.ID, rs.RepoID, c.SHA)
		}
	}).ContextMenu(func(m *ui.Menu) {
		ws := st.ActiveWorkspace.Peek()
		wsID := ""
		if ws != nil {
			wsID = ws.ID
		}
		if wsID != "" {
			rs.DetailMode.Set(state.DetailDiff)
			st.SelectCommit(wsID, rs.RepoID, c.SHA)
		}
		branchLabel := ""
		for _, b := range rs.Branches.Peek() {
			if b.IsCurrent {
				branchLabel = b.Name
				break
			}
		}

		// 1. New Branch from Commit
		m.Item(st.Locale.T("commits.menu.newBranch")).OnClick(func() {
			openQuickCreateBranchDialog(st, rs, c.SHA)
		})
		// 2. New Tag on Commit
		m.Item(st.Locale.T("commits.menu.newTag")).OnClick(func() {
			st.OpenDialog(state.DialogTags)
		})
		// 3. Checkout Commit
		m.Item(st.Locale.T("commits.menu.checkoutCommit")).Disabled(it.IsHead || st.Ctx == nil || wsID == "").OnClick(func() {
			state.RunTask(st, "co-commit", func(ctx context.Context) (struct{}, error) {
				return struct{}{}, st.Ctx.CheckoutCommit(ctx, wsID, rs.RepoID, c.SHA, false)
			}, func(_ struct{}, err error) {
				if err != nil {
					st.ShowError(err)
				}
				st.RefreshActiveRepo()
			})
		})
		// 4. Reset <branch> to Here… (Soft/Mixed/Hard)
		resetLabel := st.Locale.T("commits.menu.resetToHere")
		if branchLabel != "" {
			resetLabel = st.Locale.T("commits.menu.resetToHereNamed", i18n.P("branch", branchLabel))
		}
		m.Item(resetLabel).Disabled(st.Ctx == nil || wsID == "").OnClick(func() {
			st.ResetCommitTarget.Set(c.SHA)
			st.OpenDialog(state.DialogResetCommit)
		})
		m.Separator()
		// 5. Cherry-Pick Commit
		m.Item(st.Locale.T("commits.menu.cherryPick")).Disabled(st.Ctx == nil || wsID == "").OnClick(func() {
			state.RunTask(st, "cp-commit", func(ctx context.Context) (struct{}, error) {
				return struct{}{}, st.Ctx.CherryPickCommit(ctx, wsID, rs.RepoID, c.SHA)
			}, func(_ struct{}, err error) {
				if err != nil {
					st.ShowError(err)
				}
				st.RefreshActiveRepo()
			})
		})
		// 6. Revert Commit
		m.Item(st.Locale.T("commits.menu.revert")).Disabled(st.Ctx == nil || wsID == "").OnClick(func() {
			st.OpenConfirm(
				st.Locale.T("commits.revert.confirmTitle", i18n.P("sha", short)),
				st.Locale.T("commits.revert.confirmDescription", i18n.P("subject", c.MessageSummary)),
				st.Locale.T("commits.action.revert"),
				false,
				func() {
					state.RunTask(st, "rev-commit", func(ctx context.Context) (struct{}, error) {
						return struct{}{}, st.Ctx.RevertCommit(ctx, wsID, rs.RepoID, c.SHA)
					}, func(_ struct{}, err error) {
						if err != nil {
							st.ShowError(err)
						}
						st.RefreshActiveRepo()
					})
				},
			)
		})
		// 7. Create Fixup Commit
		hasStaged := false
		for _, f := range rs.WorkingCopy.Peek().Files {
			if f.Staged {
				hasStaged = true
				break
			}
		}
		isMerge := len(c.Parents) > 1
		m.Item(st.Locale.T("commits.menu.createFixup")).Disabled(!hasStaged || isMerge || st.Ctx == nil || wsID == "").OnClick(func() {
			state.RunTask(st, "fixup-commit", func(ctx context.Context) (string, error) {
				return st.Ctx.CreateFixupCommit(ctx, wsID, rs.RepoID, c.SHA)
			}, func(_ string, err error) {
				if err != nil {
					st.ShowError(err)
				}
				st.RefreshActiveRepo()
			})
		})
		// 8. Interactive Rebase from Here
		m.Item(st.Locale.T("branches.menu.interactiveRebase")).Disabled(st.Ctx == nil || wsID == "").OnClick(func() {
			base := c.SHA + "^"
			if len(c.Parents) > 0 {
				base = c.Parents[0]
			}
			rebase.OpenInteractiveRebase(st, base)
		})
		m.Separator()
		// 9. Explain Commit (AI)
		m.Item(st.Locale.T("commits.header.explainTitle")).Disabled(st.Ctx == nil || wsID == "").OnClick(func() {
			ai.OpenPreview(st, "commit_explain", func(ctx context.Context) (app.AIPreviewPayload, error) {
				return st.Ctx.BuildCommitExplainPreview(ctx, wsID, rs.RepoID, c.SHA)
			}, st.Locale.T("commits.action.copy"), func(resp string) {
				ui.Current().WriteClipboard(resp)
				ui.Current().Toast(st.Locale.T("commits.explain.copied"))
			})
		})
		// 10. Copy SHA & Copy Commit Info
		m.Item(st.Locale.T("commits.menu.copySha")).OnClick(func() {
			ui.Current().WriteClipboard(c.SHA)
			ui.Current().Toast(st.Locale.T("commits.menu.copied"))
		})
		m.Item(st.Locale.T("commits.menu.copyInfo")).OnClick(func() {
			info := fmt.Sprintf("%s\nAuthor: %s <%s>\nDate: %s\n\n%s",
				c.SHA, c.Author, c.AuthorEmail, st.FormatUnixTimestamp(c.Time), c.MessageSummary)
			ui.Current().WriteClipboard(info)
			ui.Current().Toast(st.Locale.T("commits.menu.copied"))
		})
	})
}

func splitFixupPrefix(summary string) (badge, rest string) {
	trimmed := strings.TrimSpace(summary)
	for _, p := range []string{"fixup!", "squash!", "amend!"} {
		if strings.HasPrefix(trimmed, p+" ") {
			return p, strings.TrimSpace(strings.TrimPrefix(trimmed, p+" "))
		}
	}
	return "", summary
}

type displayCommitRef struct {
	Name          string
	Tooltip       string
	Kind          domain.CommitRefKind
	SyncedRemotes []string
}

func collapseCommitRefs(refs []domain.CommitRef) []displayCommitRef {
	if len(refs) == 0 {
		return nil
	}
	nonTag := make(map[string]bool, len(refs))
	for _, r := range refs {
		if r.Kind != domain.CommitRefTag {
			nonTag[r.Name] = true
		}
	}

	synced := make(map[string][]string)
	out := make([]displayCommitRef, 0, len(refs))
	seenName := make(map[string]bool, len(refs))
	for _, r := range refs {
		if r.Kind != domain.CommitRefTag {
			if idx := strings.IndexByte(r.Name, '/'); idx > 0 {
				rest := r.Name[idx+1:]
				if nonTag[rest] {
					synced[rest] = append(synced[rest], r.Name)
					continue
				}
			}
			if seenName[r.Name] {
				continue
			}
			seenName[r.Name] = true
		}
		out = append(out, displayCommitRef{
			Name:    r.Name,
			Tooltip: r.Name,
			Kind:    r.Kind,
		})
	}
	for i := range out {
		if out[i].Kind == domain.CommitRefTag {
			continue
		}
		if remotes := synced[out[i].Name]; len(remotes) > 0 {
			out[i].Kind = domain.CommitRefLocalBranch
			out[i].SyncedRemotes = remotes
			out[i].Tooltip = fmt.Sprintf("%s (%s)", out[i].Name, strings.Join(remotes, ", "))
		}
	}
	return out
}

func openQuickCreateBranchDialog(st *state.AppState, rs *state.RepoUIState, fromSHA string) {
	if st.Ctx == nil {
		return
	}
	ws := st.ActiveWorkspace.Peek()
	if ws == nil {
		return
	}
	short := fromSHA
	if len(short) > 7 {
		short = short[:7]
	}
	branchName := "branch-" + short
	st.OpenConfirm(
		st.Locale.T("commits.menu.newBranch"),
		st.Locale.T("branches.newBranch.quickCreateConfirm", i18n.P("name", branchName), i18n.P("sha", short)),
		st.Locale.T("branches.newBranch.createAndCheckout"),
		false,
		func() {
			state.RunTask(st, "branch-from-commit", func(ctx context.Context) (struct{}, error) {
				if err := st.Ctx.CreateBranch(ctx, ws.ID, rs.RepoID, branchName, fromSHA, false); err != nil {
					return struct{}{}, err
				}
				return struct{}{}, st.Ctx.CheckoutBranch(ctx, ws.ID, rs.RepoID, branchName, false)
			}, func(_ struct{}, err error) {
				if err != nil {
					st.ShowError(err)
				}
				st.RefreshActiveRepo()
			})
		},
	)
}
