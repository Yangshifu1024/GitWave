package changes

import (
	"context"
	"fmt"
	"runtime"
	"strings"
	"unicode/utf8"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/ai"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

var conventionalCommitTypes = []string{
	"Type",
	"feat",
	"fix",
	"chore",
	"docs",
	"style",
	"refactor",
	"perf",
	"test",
	"build",
	"ci",
}

// ReplaceCommitPrefix sets or replaces a conventional commit `<type>: ` prefix on line 1.
func ReplaceCommitPrefix(msg, kind string) string {
	lines := strings.SplitN(msg, "\n", 2)
	first := lines[0]
	for _, t := range conventionalCommitTypes[1:] {
		if strings.HasPrefix(first, t+": ") {
			first = strings.TrimPrefix(first, t+": ")
			break
		}
		if strings.HasPrefix(first, t+"(") {
			if idx := strings.Index(first, "): "); idx >= 0 {
				first = first[idx+3:]
				break
			}
		}
	}
	if kind != "" && kind != "Type" {
		first = kind + ": " + first
	}
	if len(lines) > 1 {
		return first + "\n" + lines[1]
	}
	return first
}

// Composer renders the full-width bottom Commit Composer as a unified input card:
// borderless multiline commit editor above a compact integrated action bar.
func Composer(st *state.AppState, rs *state.RepoUIState) {
	if ws := st.ActiveWorkspace.Peek(); ws != nil {
		st.LoadSigningConfig(ws.ID, rs.RepoID)
	}
	commitType := ui.NewSignal("Type")
	aiGenerating := ui.NewSignal(false)

	stagedCount := func() int {
		n := 0
		for _, f := range rs.WorkingCopy.Get().Files {
			if f.Staged {
				n++
			}
		}
		return n
	}

	ui.Watch(func() string { return commitType.Get() }, func(kind, prev string) {
		if kind == prev || kind == "Type" {
			return
		}
		rs.CommitMessage.Set(ReplaceCommitPrefix(rs.CommitMessage.Peek(), kind))
	})

	// Detect amend toggle to load HEAD commit message & preserve draft backup.
	ui.Watch(func() bool { return rs.CommitAmend.Get() }, func(on, prev bool) {
		if on == prev {
			return
		}
		wc := rs.WorkingCopy.Peek()
		if on {
			if rs.AmendTarget.Peek().SHA != "" {
				return
			} // Keep the original target across pane remounts.
			if cur := rs.CommitMessage.Peek(); strings.TrimSpace(cur) != "" {
				rs.CommitDraftBackup.Set(cur)
			}
			rs.AmendTarget.Set(gitcli.AmendTarget{Branch: wc.Branch, SHA: wc.SHA})
			if wc.HeadMessage != nil && strings.TrimSpace(*wc.HeadMessage) != "" {
				rs.CommitMessage.Set(strings.TrimSpace(*wc.HeadMessage))
			}
		} else {
			rs.AmendTarget.Set(gitcli.AmendTarget{})
		}
	})

	targetChanged := func() bool {
		if !rs.CommitAmend.Get() {
			return false
		}
		wc := rs.WorkingCopy.Get()
		t := rs.AmendTarget.Get()
		return t.SHA == "" || t.SHA != wc.SHA || t.Branch != wc.Branch
	}
	cannotSubmit := func() bool {
		return rs.CommitPending.Get() || strings.TrimSpace(rs.CommitMessage.Get()) == "" || targetChanged() || (!rs.CommitAmend.Get() && rs.RepoOpState.Get() != app.RepoStateMerging && stagedCount() == 0)
	}
	submitCommit := func() {
		ws := st.ActiveWorkspace.Peek()
		if st.Ctx == nil || ws == nil {
			return
		}
		msg := strings.TrimSpace(rs.CommitMessage.Peek())
		if cannotSubmit() {
			return
		}
		amend := rs.CommitAmend.Peek()
		target := rs.AmendTarget.Peek()
		rs.CommitPending.Set(true)
		state.RunTask(st, "commit:"+rs.RepoID, func(ctx context.Context) (string, error) {
			if amend {
				return st.Ctx.AmendCommitAt(ctx, ws.ID, rs.RepoID, msg, target)
			}
			return st.Ctx.Commit(ctx, ws.ID, rs.RepoID, msg)
		}, func(sha string, err error) {
			rs.CommitPending.Set(false)
			if err != nil {
				st.ShowError(err)
				return
			}
			rs.CommitMessage.Set("")
			rs.CommitDraftBackup.Set("")
			rs.CommitAmend.Set(false)
			rs.AmendTarget.Set(gitcli.AmendTarget{})
			commitType.Set("Type")
			st.StatusText.Set(st.Locale.T("changes.committed", i18n.P("sha", shortCommit(sha))))
			st.RefreshActiveRepo()
		})
	}

	buildTypeOptions := func() []kit.SelectOption {
		opts := make([]kit.SelectOption, 0, len(conventionalCommitTypes))
		opts = append(opts, kit.SelectOption{
			Value: "Type",
			Label: st.Locale.R("changes.messageBox.typeLabel"),
		})
		for _, t := range conventionalCommitTypes[1:] {
			opts = append(opts, kit.SelectOption{Value: t, Label: t})
		}
		return opts
	}

	buildAIMenu := func(m *ui.Menu) {
		m.Item(st.Locale.T("ai.preview.open") + "…").OnClick(func() {
			ws := st.ActiveWorkspace.Peek()
			if st.Ctx == nil || ws == nil {
				return
			}
			ai.OpenPreview(st, "commit", func(ctx context.Context) (app.AIPreviewPayload, error) {
				return st.Ctx.BuildCommitPreview(ctx, ws.ID, rs.RepoID)
			}, st.Locale.T("changes.messageBox.useGenerated"), func(resp string) {
				if cur := rs.CommitMessage.Peek(); strings.TrimSpace(cur) != "" {
					rs.CommitDraftBackup.Set(cur)
				}
				rs.CommitMessage.Set(strings.TrimSpace(resp))
			})
		})
		m.Item(st.Locale.T("ai.preview.direct")).Disabled(aiGenerating.Peek()).OnClick(func() {
			ws := st.ActiveWorkspace.Peek()
			if st.Ctx == nil || ws == nil {
				return
			}
			aiGenerating.Set(true)
			state.RunTask(st, "ai-direct-commit:"+rs.RepoID, func(ctx context.Context) (string, error) {
				payload, err := st.Ctx.BuildCommitPreview(ctx, ws.ID, rs.RepoID)
				if err != nil {
					return "", err
				}
				if payload.PrivateKeyWarning {
					st.Ctx.DiscardPreview(payload.PreviewID)
					return "", fmt.Errorf("%s", st.Locale.T("changes.ai.privateKeyDirectBlocked"))
				}
				res, err := st.Ctx.ConfirmAndSendPreview(ctx, ws.ID, rs.RepoID, payload.PreviewID, nil, nil)
				if err != nil {
					return "", err
				}
				return strings.TrimSpace(res.Content), nil
			}, func(text string, err error) {
				aiGenerating.Set(false)
				if err != nil {
					st.ShowError(err)
					return
				}
				if cur := rs.CommitMessage.Peek(); strings.TrimSpace(cur) != "" {
					rs.CommitDraftBackup.Set(cur)
				}
				rs.CommitMessage.Set(text)
			})
		})
	}

	ui.Column().Style(
		kit.FillAll,
		s.Padding(8, 12),
		kit.BorderTop,
		s.Background(s.Palette.Surface),
	).Children(func() {
		// Unified Commit Card
		ui.Column().Style(
			kit.FillAll,
			s.Radius(10),
			s.BorderWidth(1),
			s.BorderColor(s.Palette.Border),
			s.Hover(s.BorderColor(s.Palette.BorderStrong)),
			s.Background(s.Palette.Background),
			s.Overflow(s.Clip),
		).Children(func() {
			// Borderless multiline commit message editor
			input := ui.TextAreaBase(rs.CommitMessage).
				Placeholder(st.Locale.TR("changes.messageBox.placeholder")).
				Lines(2, 8)
			input.Label(st.Locale.TR("changes.messageBox.ariaLabel")).
				Style(
					s.Grow(1),
					s.Width(s.Fill),
					s.MinHeight(48),
					s.Padding(10, 12, 6, 12),
					s.Overflow(s.Clip),
				)
			input.OnKey(func(e ui.KeyEvent) bool {
				if e.Key == ui.KeyEnter && (e.Mods&ui.Cmd != 0 || e.Mods&ui.Ctrl != 0) {
					submitCommit()
					return true
				}
				return false
			})

			// Integrated compact bottom action bar
			ui.Row().Style(
				s.Width(s.Fill),
				s.Padding(6, 10),
				s.Gap(8),
				s.Align(s.Center),
				kit.BorderTop,
				s.Background(s.Palette.Surface),
			).Children(func() {
				// Left: Type selector, Amend checkbox, contextual status/draft restore
				ui.Dynamic(func() {
					kit.LabeledSelect(commitType, buildTypeOptions()).Style(
						s.Height(28),
						s.MinWidth(96),
						s.Width(104),
						s.Padding(0, 8),
					)
				})
				ui.Dynamic(func() {
					ui.Checkbox(rs.CommitAmend, st.Locale.R("changes.messageBox.amend")).
						Tooltip(st.Locale.R("changes.messageBox.amendTitle"))
				})

				ui.Show(targetChanged, func() {
					ui.Badge(st.Locale.TR("changes.amend.targetChanged")).Style(s.TextColor(s.Palette.Warning))
				})

				ui.Show(func() bool { return rs.CommitDraftBackup.Get() != "" }, func() {
					kit.GhostButton(icons.Undo, st.Locale.TR("changes.messageBox.restoreDraft"), func() {
						backup := rs.CommitDraftBackup.Peek()
						if backup != "" {
							rs.CommitMessage.Set(backup)
							rs.CommitDraftBackup.Set("")
						}
					})
				})

				ui.Spacer()

				// Right: Char counter, shortcut hint, AI Generate menu, Commit primary button
				ui.Show(func() bool { return strings.TrimSpace(rs.CommitMessage.Get()) != "" }, func() {
					ui.Dynamic(func() {
						chars, firstLine := commitMessageStats(rs.CommitMessage.Get())
						if firstLine > 72 {
							ui.Text(st.Locale.R("changes.messageBox.charCountFirstLine",
								i18n.P("chars", chars),
								i18n.P("firstLine", firstLine),
							)).Style(s.FontSize(11), s.TextColor(s.Palette.Warning), s.SingleLine(true))
							return
						}
						ui.Text(st.Locale.R("changes.messageBox.charCount", i18n.P("chars", chars))).
							Style(s.FontSize(11), s.TextColor(s.Palette.TextMuted), s.SingleLine(true))
					})
				})

				ui.Text(commitShortcutHint()).Style(
					s.FontSize(11),
					s.TextColor(s.Palette.TextMuted),
					s.SingleLine(true),
				)

				genBtn := ui.Button("").
					Label(st.Locale.TR("changes.messageBox.generate")).
					Tooltip(st.Locale.TR("changes.messageBox.generateTitle")).
					Style(s.Height(28), s.Padding(0, 10), s.Gap(5), s.Align(s.Center)).
					Menu(buildAIMenu)
				genBtn.Children(func() {
					ui.Icon(icons.Sparkles).Style(s.Width(13), s.Height(13), s.TextColor(s.Palette.Accent))
					ui.Text(func() string {
						if aiGenerating.Get() {
							return st.Locale.R("changes.messageBox.generating")
						}
						return st.Locale.R("changes.messageBox.generate")
					}).Style(s.FontSize(12), s.SingleLine(true))
					ui.Box().Style(s.Width(10), s.Height(10), s.NoShrink(true), s.AlignSelf(s.Center)).
						Draw(func(p *ui.Painter, r ui.Rect) {
							var path ui.Path
							path.MoveTo(r.X+r.W*0.1, r.Y+r.H*0.3).LineTo(r.X+r.W*0.5, r.Y+r.H*0.7).LineTo(r.X+r.W*0.9, r.Y+r.H*0.3)
							p.StrokePath(&path, 1.5, s.Palette.TextMuted)
						})
				})

				ui.Dynamic(func() {
					if cfg := rs.SigningConfig.Get(); cfg != nil && cfg.Enabled {
						label := st.Locale.R("commits.signature.willSign", i18n.P("format", cfg.Format))
						ui.Icon(icons.Lock).Label(label).Tooltip(label).Style(s.Width(15), s.Height(15))
					}
				})
				ui.PrimaryButton(func() string {
					if rs.CommitAmend.Get() {
						return st.Locale.R("changes.messageBox.amendCommit")
					}
					if rs.RepoOpState.Get() == app.RepoStateMerging {
						return st.Locale.R("changes.action.commitMerge")
					}
					n := stagedCount()
					if n == 1 {
						return st.Locale.R("changes.messageBox.commitFiles_one", i18n.P("count", n))
					}
					if n > 1 {
						return st.Locale.R("changes.messageBox.commitFiles_other", i18n.P("count", n))
					}
					return st.Locale.R("changes.messageBox.commit")
				}).Style(s.Height(28), s.Padding(0, 14), s.MinWidth(84)).Disabled(cannotSubmit).OnClick(submitCommit)
			})
		})
	})
}

func commitMessageStats(msg string) (chars int, firstLine int) {
	chars = utf8.RuneCountInString(strings.TrimSpace(msg))
	line, _, _ := strings.Cut(msg, "\n")
	firstLine = utf8.RuneCountInString(line)
	return chars, firstLine
}

func commitShortcutHint() string {
	if runtime.GOOS == "darwin" {
		return "⌘↵"
	}
	return "Ctrl+↵"
}

func shortCommit(sha string) string {
	if len(sha) > 7 {
		return sha[:7]
	}
	return sha
}
