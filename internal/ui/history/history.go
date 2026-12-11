package history

import (
	"fmt"
	"path/filepath"
	"sync"
	"time"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/branches"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/rebase"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// View renders the 1:1 legacy History perspective:
// 52-DIP History Header -> Optional Collapsible Search Panel ->
// Vertical Split [ Aligned Commit Table / Full-Width Commit Header + Directory Tree | Diff / Blame ].
func View(st *state.AppState) {
	ui.Dynamic(func() {
		repo := st.ActiveRepoReactive()
		if repo == nil {
			kit.EmptyState(
				st.Locale.TR("app.emptyState.noRepoTitle"),
				st.Locale.TR("app.emptyState.noRepoDescription"),
			)
			return
		}
		rs := st.RepoState(repo.ID)
		c := ui.Current()
		winSize := c.Size()

		graphItems := ui.NewMemoFunc(func() []GraphItem {
			commits := rs.Commits.Get()
			art := rs.GraphRows.Get()
			headSHA := rs.WorkingCopy.Get().SHA
			return BuildGraphItems(commits, art, headSHA)
		}, nil)

		var searchMu sync.Mutex
		var searchTimer *time.Timer
		stopSearchTimer := func() {
			searchMu.Lock()
			if searchTimer != nil {
				searchTimer.Stop()
				searchTimer = nil
			}
			searchMu.Unlock()
		}
		type filters struct{ query, author, path string }
		currentFilters := func() filters { return filters{rs.SearchQuery.Peek(), rs.SearchAuthor.Peek(), rs.SearchPath.Peek()} }
		ui.OnCleanup(stopSearchTimer)
		clearSearch := func() {
			stopSearchTimer()
			rs.SearchQuery.Set("")
			rs.SearchPath.Set("")
			rs.SearchAuthor.Set("")
			st.CancelTask("history-search:" + repo.ID)
			rs.HistorySearchRunning.Set(false)
			rs.HistorySearchResults.Set(nil)
			rs.HistorySearchMatched.Set(nil)
			rs.HistorySearchHasMore.Set(false)
			rs.HistorySearchCursor.Set("")
			rs.HistorySearchScanned.Set(0)
		}
		scheduleSearch := func(q filters) {
			searchMu.Lock()
			if searchTimer != nil {
				searchTimer.Stop()
			}
			searchTimer = time.AfterFunc(250*time.Millisecond, func() {
				st.Post(func() {
					if ws := st.ActiveWorkspace.Peek(); ws != nil && st.ActiveRepoID.Peek() == rs.RepoID && rs.HistorySearchOpen.Peek() && q == currentFilters() {
						st.RunHistorySearch(ws.ID, rs.RepoID, q.query, q.author, true)
					}
				})
			})
			searchMu.Unlock()
		}
		ui.Watch(func() filters { return filters{rs.SearchQuery.Get(), rs.SearchAuthor.Get(), rs.SearchPath.Get()} }, func(q, prev filters) {
			if q == prev {
				return
			}
			if !rs.HistorySearchOpen.Peek() && q == (filters{}) {
				stopSearchTimer()
				return
			}
			st.CancelTask("history-search:" + repo.ID)
			rs.HistorySearchResults.Set(nil)
			rs.HistorySearchMatched.Set(nil)
			rs.HistorySearchHasMore.Set(false)
			rs.HistorySearchRunning.Set(false)
			scheduleSearch(q)
		})

		topHeader := func() {
			ui.Row().Style(
				s.Height(52),
				s.Width(s.Fill),
				s.Padding(0, 12),
				s.Gap(8),
				s.Align(s.Center),
				kit.BorderBottom,
			).Children(func() {
				ui.Text(st.Locale.TR("app.workbench.history")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
				ui.Box().Style(s.Width(1), s.Height(16), s.Background(s.Palette.Border))

				ui.Text(func() string {
					if repo.Nickname != nil && *repo.Nickname != "" {
						return *repo.Nickname
					}
					return filepath.Base(repo.Path)
				}).Style(s.FontSize(13), s.FontWeight(s.Medium), s.SingleLine(true))

				branches.BranchPickerPopover(st, rs)
				branches.RefreshButton(st, rs)
				ui.Button(st.Locale.TR("commits.inspect.compare")).OnClick(func() { rs.OpenComparison("", "HEAD", true) })

				ui.Show(func() bool { return rs.FixupCommitCount.Get() > 0 }, func() {
					ui.Button(func() string {
						return fmt.Sprintf("%s (%d)", st.Locale.R("branches.irebase.applyAllFixups"), rs.FixupCommitCount.Get())
					}).OnClick(func() {
						rebase.OpenApplyAllFixups(st)
					})
				})

				ui.Spacer()

				branches.ActivityStrip(st, rs)

				ui.Button("").Tooltip(st.Locale.TR("app.workbench.search")).Style(
					s.Dynamic(func() s.Attr {
						if rs.HistorySearchOpen.Get() {
							return s.Of(s.Background(s.Palette.Selection), s.BorderColor(s.Palette.Focus))
						}
						return s.Attr{}
					}),
				).Children(func() {
					icons.Render(icons.Search, 14)
					ui.Text(st.Locale.TR("app.workbench.search")).Style(s.FontSize(12))
				}).OnClick(func() {
					next := !rs.HistorySearchOpen.Peek()
					rs.HistorySearchOpen.Set(next)
					if !next {
						clearSearch()
					}
				})
			})
		}

		collapsibleSearch := func() {
			ui.Show(rs.HistorySearchOpen, func() {
				ui.Column().Style(
					s.Width(s.Fill),
					s.Padding(8, 12),
					s.Gap(6),
					s.Background(s.Palette.Surface),
					kit.BorderBottom,
				).Children(func() {
					ui.Row().Style(s.Gap(8), s.Align(s.Center), s.Width(s.Fill)).Children(func() {
						sf := ui.SearchField(rs.SearchQuery).
							Placeholder(st.Locale.TR("app.workbench.searchHint")).
							OnSubmit(func() {
								results := rs.HistorySearchResults.Peek()
								if len(results) > 0 {
									if ws := st.ActiveWorkspace.Peek(); ws != nil {
										st.LocateCommit(ws.ID, rs.RepoID, results[0].SHA)
									}
								} else if ws := st.ActiveWorkspace.Peek(); ws != nil {
									st.RunHistorySearch(ws.ID, rs.RepoID, rs.SearchQuery.Peek(), "", true)
								}
							}).Style(s.Grow(1))
						sf.OnKey(func(e ui.KeyEvent) bool {
							if e.Key == ui.KeyEscape {
								rs.HistorySearchOpen.Set(false)
								clearSearch()
								return true
							}
							return false
						})
						sf.Focus()
						ui.TextInput(rs.SearchAuthor).Placeholder(st.Locale.TR("commits.inspect.byAuthor")).Style(s.Width(110))
						ui.TextInput(rs.SearchPath).Placeholder(st.Locale.TR("commits.inspect.byPath")).Style(s.Width(140))

						ui.Button(st.Locale.TR("app.workbench.clearSearch")).OnClick(clearSearch)
					})

					ui.Show(func() bool {
						return rs.SearchQuery.Get() != "" || rs.SearchAuthor.Get() != "" || rs.SearchPath.Get() != "" || len(rs.HistorySearchResults.Get()) > 0
					}, func() {
						ui.Row().Style(s.Gap(8), s.Align(s.Center), s.Width(s.Fill)).Children(func() {
							ui.Show(rs.HistorySearchRunning, func() {
								ui.Spinner()
							})
							ui.Text(func() string {
								return st.Locale.R("app.workbench.searchSummary",
									i18n.P("matches", len(rs.HistorySearchResults.Get())),
									i18n.P("scanned", rs.HistorySearchScanned.Get()),
								)
							}).Style(kit.MutedSmall)
							ui.Spacer()
							ui.Show(func() bool { return rs.HistorySearchHasMore.Get() }, func() {
								ui.Button(st.Locale.TR("palette.continueSearch")).Disabled(rs.HistorySearchRunning).OnClick(func() {
									if ws := st.ActiveWorkspace.Peek(); ws != nil {
										st.RunHistorySearch(ws.ID, rs.RepoID, rs.SearchQuery.Peek(), "", false)
									}
								})
							})
						})

						ui.Show(func() bool { return len(rs.HistorySearchResults.Get()) > 0 }, func() {
							ui.List(rs.HistorySearchResults, func(c domain.CommitSummary) string { return "sr:" + c.SHA }, func(c domain.CommitSummary, r ui.ListRow) {
								short := c.SHA
								if len(short) > 8 {
									short = short[:8]
								}
								ui.Row().Style(
									s.Padding(4, 8),
									s.Gap(8),
									s.Align(s.Center),
									s.Width(s.Fill),
									s.Hover(s.Background(s.Palette.SurfaceHover)),
								).Children(func() {
									ui.Text(short).Style(kit.MonoSmall, s.TextColor(s.Palette.Accent), s.Width(68))
									ui.Text(c.MessageSummary).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1))
									ui.Text(c.Author).Style(kit.MutedSmall, s.Width(110), s.SingleLine(true))
								}).OnClick(func() {
									if ws := st.ActiveWorkspace.Peek(); ws != nil {
										st.LocateCommit(ws.ID, rs.RepoID, c.SHA)
									}
								})
							}).RowHeight(26).Style(s.Height(140), s.Width(s.Fill), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Radius(6))
						})
					})
				})
			})
		}

		topPane := func() {
			ui.Column().Style(kit.FillAll).Children(func() {
				collapsibleSearch()

				// Table Header Row (responsive columns + globally aligned Graph column)
				RenderGraphHeader(st, rs, func() float32 { return winSize.Get().Width })

				// Virtualized commit graph list with keyboard navigation
				list := ui.List(graphItems, func(it GraphItem) string { return it.Commit.SHA }, func(it GraphItem, r ui.ListRow) {
					RenderGraphRow(st, rs, it, func() float32 { return winSize.Get().Width })
				}).RowHeight(29).NearEnd(40).EndReached(func(_ int) {
					if ws := st.ActiveWorkspace.Peek(); ws != nil {
						st.LoadHistoryMore(ws.ID, rs.RepoID)
					}
				}).Style(s.Grow(1), s.Width(s.Fill))

				scrollPending := func(seq uint64, sha string, items []GraphItem) {
					if seq == 0 || sha == "" || seq == rs.LocateHandledSeq {
						return
					}
					for i, it := range items {
						if it.Commit.SHA == sha {
							rs.LocateHandledSeq = seq
							list.ScrollTo(i, s.Center)
							return
						}
					}
				}
				type locateKey struct {
					seq   uint64
					sha   string
					count int
				}
				ui.Watch(func() locateKey {
					return locateKey{
						seq:   rs.LocateCommitSeq.Get(),
						sha:   rs.LocateCommitSHA.Get(),
						count: len(graphItems.Get()),
					}
				}, func(cur, _ locateKey) {
					scrollPending(cur.seq, cur.sha, graphItems.Peek())
				})
				scrollPending(rs.LocateCommitSeq.Peek(), rs.LocateCommitSHA.Peek(), graphItems.Peek())

				list.OnKey(func(e ui.KeyEvent) bool {
					return handleCommitListKey(st, rs, e, list)
				})
			})
		}

		bottomPane := func() {
			ui.DynamicOn(func() *state.HistoryInspection { return rs.Inspection.Get() }, func(req *state.HistoryInspection) {
				if req == nil {
					CommitDetailsPane(st, rs)
					return
				}
				renderInspection(st, rs, *req)
			})
		}

		ui.Column().Style(kit.FillAll).Children(func() {
			topHeader()
			ui.Box().Style(s.Grow(1), s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
				ui.SplitVerticalPercent(st.Layout.HistoryPct, topPane, bottomPane).
					Reset(42).
					Limits(ui.SplitLimits{FirstMin: 160, SecondMin: 180}).
					Style(kit.FillAll)
			})
		})
	})
}

func handleCommitListKey(st *state.AppState, rs *state.RepoUIState, e ui.KeyEvent, list *ui.ListElement[GraphItem, string]) bool {
	commits := rs.Commits.Peek()
	if len(commits) == 0 {
		return false
	}
	cur := rs.SelectedCommit.Peek()
	idx := -1
	for i, c := range commits {
		if c.SHA == cur {
			idx = i
			break
		}
	}
	next := -1
	switch e.Key {
	case ui.KeyDown:
		if idx < len(commits)-1 {
			next = idx + 1
		}
	case ui.KeyUp:
		if idx > 0 {
			next = idx - 1
		} else if idx < 0 {
			next = 0
		}
	case ui.KeyPageDown:
		next = min(len(commits)-1, max(0, idx)+10)
	case ui.KeyPageUp:
		next = max(0, idx-10)
	case ui.KeyHome:
		next = 0
	case ui.KeyEnd:
		next = len(commits) - 1
	default:
		return false
	}
	if next >= 0 && next < len(commits) {
		if list != nil {
			list.ScrollTo(next, 0)
		}
		if ws := st.ActiveWorkspace.Peek(); ws != nil {
			rs.DetailMode.Set(state.DetailDiff)
			st.SelectCommit(ws.ID, rs.RepoID, commits[next].SHA)
		}
		return true
	}
	return false
}
