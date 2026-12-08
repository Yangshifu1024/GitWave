package dialogs

import (
	"context"
	"strings"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// WorkspaceDialogs mounts Create, Rename, Delete, and Export/Import workspace modals.
func WorkspaceDialogs(st *state.AppState) {
	createOpen := ui.NewSignal(false)
	createName := ui.NewSignal("")
	creating := ui.NewSignal(false)
	renameOpen := ui.NewSignal(false)
	renameName := ui.NewSignal("")
	renaming := ui.NewSignal(false)
	deleteOpen := ui.NewSignal(false)
	transferOpen := ui.NewSignal(false)
	transferStatus := ui.NewSignal("")

	ui.Watch(func() state.DialogKind { return st.ActiveDialog.Get() }, func(k, _ state.DialogKind) {
		createOpen.Set(k == state.DialogCreateWorkspace)
		renameOpen.Set(k == state.DialogRenameWorkspace)
		deleteOpen.Set(k == state.DialogDeleteWorkspace)
		transferOpen.Set(k == state.DialogWorkspaceTransfer)
		if k == state.DialogCreateWorkspace {
			createName.Set("")
			creating.Set(false)
		}
		if k == state.DialogRenameWorkspace {
			renaming.Set(false)
			if ws := st.ActiveWorkspace.Peek(); ws != nil {
				renameName.Set(ws.Name)
			}
		}
	})

	submitCreate := func() {
		name := strings.TrimSpace(createName.Peek())
		if st.Ctx == nil || creating.Peek() || name == "" {
			return
		}
		creating.Set(true)
		state.RunTask(st, "ws-create", func(ctx context.Context) (domain.Workspace, error) {
			return st.Ctx.CreateWorkspace(ctx, name)
		}, func(ws domain.Workspace, err error) {
			creating.Set(false)
			if err != nil {
				st.ShowError(err)
				return
			}
			createName.Set("")
			st.CloseDialog()
			st.LoadWorkspaces(ws.ID)
		})
	}

	submitRename := func() {
		ws := st.ActiveWorkspace.Peek()
		newName := strings.TrimSpace(renameName.Peek())
		if st.Ctx == nil || ws == nil || renaming.Peek() || newName == "" {
			return
		}
		renaming.Set(true)
		state.RunTask(st, "ws-rename", func(ctx context.Context) (struct{}, error) {
			_, err := st.Ctx.RenameWorkspace(ctx, ws.ID, newName)
			return struct{}{}, err
		}, func(_ struct{}, err error) {
			renaming.Set(false)
			if err != nil {
				st.ShowError(err)
				return
			}
			st.CloseDialog()
			st.LoadWorkspaces(ws.ID)
		})
	}

	// Create Workspace
	ui.Dialog(createOpen, func(panel ui.Element) {
		panel.Style(s.Width(420), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("commits.workspace.createTitle")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.TextInput(createName).Placeholder(st.Locale.TR("workspace.create.namePlaceholder")).OnSubmit(submitCreate).Focus()
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { st.CloseDialog() })
			ui.PrimaryButton(st.Locale.TR("workspace.create.submit")).Disabled(func() bool {
				return creating.Get() || strings.TrimSpace(createName.Get()) == ""
			}).OnClick(submitCreate)
		})
	})

	// Rename Workspace
	ui.Dialog(renameOpen, func(panel ui.Element) {
		panel.Style(s.Width(420), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(func() string {
			if ws := st.ActiveWorkspace.Get(); ws != nil {
				return st.Locale.R("workspace.rename.title", i18n.P("name", ws.Name))
			}
			return st.Locale.R("commits.workspace.renameFallback")
		}).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.TextInput(renameName).OnSubmit(submitRename).Focus()
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { st.CloseDialog() })
			ui.PrimaryButton(st.Locale.TR("common.save")).Disabled(func() bool {
				return renaming.Get() || strings.TrimSpace(renameName.Get()) == ""
			}).OnClick(submitRename)
		})
	})

	// Delete Workspace
	ui.Dynamic(func() {
		ws := st.ActiveWorkspace.Get()
		title := st.Locale.R("commits.workspace.deleteFallback")
		if ws != nil {
			title = st.Locale.R("workspace.delete.title", i18n.P("name", ws.Name))
		}
		ui.AlertDialog(
			deleteOpen,
			title,
			st.Locale.R("workspace.delete.description"),
			ui.AlertButton{Label: st.Locale.R("common.cancel"), OnClick: func() { st.CloseDialog() }},
			ui.AlertButton{Label: st.Locale.R("common.delete"), Destructive: true, OnClick: func() {
				cur := st.ActiveWorkspace.Peek()
				if st.Ctx == nil || cur == nil {
					return
				}
				id := cur.ID
				state.RunTask(st, "ws-delete", func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.DeleteWorkspace(ctx, id)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					st.ActiveWorkspace.Set(nil)
					st.ActiveRepoID.Set("")
					st.CloseDialog()
					st.LoadWorkspaces("")
				})
			}},
		)
	})

	// Export / Import Workspace (.gitwave-workspace)
	ui.Dialog(transferOpen, func(panel ui.Element) {
		panel.Style(s.Width(480), s.Padding(16), s.Gap(12), s.Radius(12))
		ui.Text(st.Locale.TR("workspace.transfer.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Text(st.Locale.TR("commits.workspace.exportDescription")).Style(kit.MutedSmall)

		ui.Row().Style(s.Gap(8)).Children(func() {
			ui.Button(func() string { return st.Locale.R("commits.workspace.exportTitle") + "…" }).Disabled(func() bool { return st.ActiveWorkspace.Get() == nil }).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				if st.Ctx == nil || ws == nil {
					return
				}
				path, err := mygo.Dialog.Save(mygo.SaveDialogOptions{
					Title:       st.Locale.T("commits.workspace.exportTitle"),
					DefaultPath: ws.Name + ".gitwave-workspace",
				})
				if err != nil || path == "" {
					return
				}
				state.RunTask(st, "ws-export", func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.ExportWorkspaceFile(ctx, ws.ID, path)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					transferStatus.Set(st.Locale.T("commits.workspace.exported", i18n.P("path", path)))
				})
			})

			ui.PrimaryButton(func() string { return st.Locale.R("commits.workspace.importTitle") + "…" }).OnClick(func() {
				if st.Ctx == nil {
					return
				}
				paths, err := mygo.Dialog.Open(mygo.OpenDialogOptions{
					Title:    st.Locale.T("commits.workspace.importTitle"),
					Multiple: false,
				})
				if err != nil || len(paths) == 0 {
					return
				}
				state.RunTask(st, "ws-import", func(ctx context.Context) (domain.Workspace, error) {
					return st.Ctx.ImportWorkspaceFile(ctx, paths[0])
				}, func(ws domain.Workspace, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					transferStatus.Set(st.Locale.T("commits.workspace.imported", i18n.P("name", ws.Name)))
					st.LoadWorkspaces(ws.ID)
				})
			})
		})

		ui.Show(func() bool { return transferStatus.Get() != "" }, func() {
			ui.Text(transferStatus).Style(kit.MonoSmall, s.TextColor(s.Palette.Success))
		})

		ui.Row().Style(s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.close")).OnClick(func() { st.CloseDialog() })
		})
	})

	for _, sig := range []*ui.Signal[bool]{createOpen, renameOpen, deleteOpen, transferOpen} {
		sigCopy := sig
		ui.Watch(func() bool { return sigCopy.Get() }, func(v, prev bool) {
			if prev && !v {
				st.CloseDialog()
			}
		})
	}
}
