package state

import (
	"context"

	"sync"
	"time"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/infra/exttools"
	"github.com/Yangshifu1024/GitWave/internal/infra/sysmon"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

// WorkbenchTab selects the active center/right workbench perspective.
type WorkbenchTab string

const (
	TabHistory WorkbenchTab = "history"
	TabChanges WorkbenchTab = "changes"
)

// DetailMode selects what the right pane of Changes/History displays.
type DetailMode string

const (
	DetailDiff      DetailMode = "diff"
	DetailConflict  DetailMode = "conflict"
	DetailImageDiff DetailMode = "image_diff"
	DetailBlame     DetailMode = "blame"
)

// SyncOp identifies which remote sync action is currently running for a repository.
type SyncOp string

const (
	SyncOpNone  SyncOp = ""
	SyncOpFetch SyncOp = "fetch"
	SyncOpPull  SyncOp = "pull"
	SyncOpPush  SyncOp = "push"
)

// DialogKind identifies the active modal overlay (empty string means none open).
type DialogKind string

const (
	DialogNone              DialogKind = ""
	DialogCreateWorkspace   DialogKind = "create_workspace"
	DialogRenameWorkspace   DialogKind = "rename_workspace"
	DialogDeleteWorkspace   DialogKind = "delete_workspace"
	DialogAddRepo           DialogKind = "add_repo"
	DialogInitRepo          DialogKind = "init_repo"
	DialogCloneRepo         DialogKind = "clone_repo"
	DialogRelinkRepo        DialogKind = "relink_repo"
	DialogEditRepo          DialogKind = "edit_repo"
	DialogAIPreview         DialogKind = "ai_preview"
	DialogPRDescription     DialogKind = "pr_description"
	DialogInteractiveRebase DialogKind = "interactive_rebase"
	DialogAskpass           DialogKind = "askpass"
	DialogPullOptions       DialogKind = "pull_options"
	DialogPushOptions       DialogKind = "push_options"
	DialogStashCreate       DialogKind = "stash_create"
	DialogStashDetail       DialogKind = "stash_detail"
	DialogTags              DialogKind = "tags"
	DialogStashes           DialogKind = "stashes"
	DialogRemotes           DialogKind = "remotes"
	DialogWorktrees         DialogKind = "worktrees"
	DialogSubmodules        DialogKind = "submodules"
	DialogHooks             DialogKind = "hooks"
	DialogIgnoreRules       DialogKind = "ignore_rules"
	DialogIgnoreFile        DialogKind = "ignore_file"
	DialogLFS               DialogKind = "lfs"
	DialogHealth            DialogKind = "health"
	DialogResetCommit       DialogKind = "reset_commit"
	DialogWorkspaceTransfer DialogKind = "workspace_transfer"
	DialogQuitConfirm       DialogKind = "quit_confirm"
	DialogConfirm           DialogKind = "confirm"
)

// SidebarRepoFilterThreshold is the minimum number of repositories in a workspace
// at which the sidebar repository filter field is shown automatically.
const SidebarRepoFilterThreshold = 6

// LayoutState manages split percentages and pane toggles synced to DesktopPreferences.
type LayoutState struct {
	NavigatorPct     *ui.Signal[float32]
	ChangesFilesPct  *ui.Signal[float32]
	ChangesEditorPct *ui.Signal[float32]
	HistoryPct       *ui.Signal[float32]
	HistoryFilesPct  *ui.Signal[float32]
	SidebarReposPct  *ui.Signal[float32]
	NavigatorVisible *ui.Signal[bool]

	saveMu         sync.Mutex
	saveTimer      func()
	saveGeneration uint64
}

// NewLayoutState builds a LayoutState initialized with default GitWave proportions.
func NewLayoutState() *LayoutState {
	var def domain.LayoutRatios
	return &LayoutState{
		NavigatorPct:     ui.NewSignal(def.Get(domain.DividerNavigator) * 100),
		ChangesFilesPct:  ui.NewSignal(def.Get(domain.DividerChangesFiles) * 100),
		ChangesEditorPct: ui.NewSignal(def.Get(domain.DividerChangesEditor) * 100),
		HistoryPct:       ui.NewSignal(def.Get(domain.DividerHistory) * 100),
		HistoryFilesPct:  ui.NewSignal(def.Get(domain.DividerHistoryFiles) * 100),
		SidebarReposPct:  ui.NewSignal(def.Get(domain.DividerSidebarRepos) * 100),
		NavigatorVisible: ui.NewSignal(true),
	}
}

// Restore applies domain.LayoutRatios (0..1) into percentage signals (0..100).
func (l *LayoutState) Restore(r domain.LayoutRatios) {
	l.NavigatorPct.Set(r.Get(domain.DividerNavigator) * 100)
	l.ChangesFilesPct.Set(r.Get(domain.DividerChangesFiles) * 100)
	l.ChangesEditorPct.Set(r.Get(domain.DividerChangesEditor) * 100)
	l.HistoryPct.Set(r.Get(domain.DividerHistory) * 100)
	l.HistoryFilesPct.Set(r.Get(domain.DividerHistoryFiles) * 100)
	l.SidebarReposPct.Set(r.Get(domain.DividerSidebarRepos) * 100)
}

// ToRatios converts current percentage signals back to domain.LayoutRatios (0..1).
func (l *LayoutState) ToRatios() domain.LayoutRatios {
	var out domain.LayoutRatios
	out.Set(domain.DividerNavigator, domain.DividerNavigator.Clamp(l.NavigatorPct.Peek()/100))
	out.Set(domain.DividerChangesFiles, domain.DividerChangesFiles.Clamp(l.ChangesFilesPct.Peek()/100))
	out.Set(domain.DividerChangesEditor, domain.DividerChangesEditor.Clamp(l.ChangesEditorPct.Peek()/100))
	out.Set(domain.DividerHistory, domain.DividerHistory.Clamp(l.HistoryPct.Peek()/100))
	out.Set(domain.DividerHistoryFiles, domain.DividerHistoryFiles.Clamp(l.HistoryFilesPct.Peek()/100))
	out.Set(domain.DividerSidebarRepos, domain.DividerSidebarRepos.Clamp(l.SidebarReposPct.Peek()/100))
	return out
}

// RepoUIState isolates per-repository workbench UI state across repository switches.
type RepoUIState struct {
	RepoID string

	ActiveTab          *ui.Signal[WorkbenchTab]
	DetailMode         *ui.Signal[DetailMode]
	WorkingCopy        *ui.Signal[domain.WorkingCopy]
	LineCounts         *ui.Signal[map[gitcli.LineCountKey][2]uint32]
	UnstagedExpanded   *ui.Signal[bool]
	StagedExpanded     *ui.Signal[bool]
	SelectedFile       *ui.Signal[string]
	SelectedFileStaged *ui.Signal[bool]
	DiffPreview        *ui.Signal[*gitcli.DiffPreview]
	SplitDiff          *ui.Signal[bool]
	SelectedLineStart  *ui.Signal[int]
	SelectedLineEnd    *ui.Signal[int]
	SelectedLineSide   *ui.Signal[int]
	InlineExplanation  *ui.Signal[string]
	InlineExplainLine  *ui.Signal[int]

	SigningConfig     *ui.Signal[*gitcli.SigningConfig]
	CommitMessage     *ui.Signal[string]
	CommitDraftBackup *ui.Signal[string]
	AmendTarget       *ui.Signal[gitcli.AmendTarget]
	CommitPending     *ui.Signal[bool]
	CommitSubject     *ui.Signal[string]
	CommitBody        *ui.Signal[string]
	CommitAmend       *ui.Signal[bool]

	Commits              *HistoryList
	MaxGraphLane         *ui.Memo[int]
	FixupCommitCount     *ui.Memo[int]
	graphSession         *gitcli.HistorySession
	pendingLocate        *gitcli.HistorySession
	historyBookmark      *historyBookmark
	HistoryStart         *ui.Signal[string]
	searchSession        *gitcli.HistorySession
	HistoryCursor        *ui.Signal[string]
	HistoryHasMore       *ui.Signal[bool]
	HistoryLoadingMore   *ui.Signal[bool]
	SelectedCommit       *ui.Signal[string]
	LocateCommitSHA      *ui.Signal[string]
	LocateCommitSeq      *ui.Signal[uint64]
	LocateHandledSeq     uint64
	CommitDetails        *ui.Signal[*domain.CommitDetails]
	CommitHeaderExpanded *ui.Signal[bool]
	SelectedCommitFile   *ui.Signal[string]
	Inspection           *ui.Signal[*HistoryInspection]
	SearchPath           *ui.Signal[string]
	SearchQuery          *ui.Signal[string]
	SearchAuthor         *ui.Signal[string]
	HistorySearchOpen    *ui.Signal[bool]
	HistorySearchResults *ui.Signal[[]domain.CommitSummary]
	HistorySearchMatched *ui.Signal[map[string]bool]
	HistorySearchScanned *ui.Signal[int]
	HistorySearchCursor  *ui.Signal[string]
	HistorySearchHasMore *ui.Signal[bool]
	HistorySearchRunning *ui.Signal[bool]

	Branches              *ui.Signal[[]domain.BranchInfo]
	SelectedBranchName    *ui.Signal[string]
	BranchesSectionOpen   *ui.Signal[bool]
	LocalBranchesOpen     *ui.Signal[bool]
	RemoteBranchesOpen    *ui.Signal[bool]
	TagsSectionOpen       *ui.Signal[bool]
	StashesSectionOpen    *ui.Signal[bool]
	WorktreesSectionOpen  *ui.Signal[bool]
	SubmodulesSectionOpen *ui.Signal[bool]
	RemotesSectionOpen    *ui.Signal[bool]
	Tags                  *ui.Signal[[]gitcli.TagInfo]
	Stashes               *ui.Signal[[]domain.StashEntry]
	Remotes               *ui.Signal[[]gitcli.RemoteInfo]
	Worktrees             *ui.Signal[[]domain.WorktreeInfo]
	Submodules            *ui.Signal[[]gitcli.SubmoduleInfo]
	RepoOpState           *ui.Signal[app.RepoOpState]

	Conflicts    *ui.Signal[[]gitcli.ConflictFile]
	ConflictPath *ui.Signal[string]
	ConflictSide *ui.Signal[*gitcli.ConflictSides]

	BlamePath  *ui.Signal[string]
	BlameLines *ui.Signal[[]domain.BlameLine]

	Refreshing  *ui.Signal[bool]
	SyncRunning *ui.Signal[bool]
	SyncOp      *ui.Signal[SyncOp]
	SyncStage   *ui.Signal[string]

	refreshPending bool // Accessed on the UI thread.
}

// NewRepoUIState allocates an isolated signal set for repoID.
func NewRepoUIState(repoID string) *RepoUIState {
	commits := newHistoryList()
	maxLane := ui.NewMemo(func() int { commits.Get(); return commits.graph.MaxLane })
	fixupCount := ui.NewMemo(func() int { commits.Get(); return commits.graph.Fixups })
	return &RepoUIState{
		RepoID:                repoID,
		ActiveTab:             ui.NewSignal(TabHistory),
		DetailMode:            ui.NewSignal(DetailDiff),
		WorkingCopy:           ui.NewSignalFunc(domain.WorkingCopy{}, nil),
		LineCounts:            ui.NewSignalFunc(map[gitcli.LineCountKey][2]uint32{}, nil),
		UnstagedExpanded:      ui.NewSignal(true),
		StagedExpanded:        ui.NewSignal(true),
		SelectedFile:          ui.NewSignal(""),
		SelectedFileStaged:    ui.NewSignal(false),
		DiffPreview:           ui.NewSignal[*gitcli.DiffPreview](nil),
		SplitDiff:             ui.NewSignal(false),
		SelectedLineStart:     ui.NewSignal(-1),
		SelectedLineEnd:       ui.NewSignal(-1),
		SelectedLineSide:      ui.NewSignal(0),
		InlineExplanation:     ui.NewSignal(""),
		InlineExplainLine:     ui.NewSignal(0),
		SigningConfig:         ui.NewSignal[*gitcli.SigningConfig](nil),
		CommitMessage:         ui.NewSignal(""),
		CommitDraftBackup:     ui.NewSignal(""),
		AmendTarget:           ui.NewSignal(gitcli.AmendTarget{}),
		CommitPending:         ui.NewSignal(false),
		CommitSubject:         ui.NewSignal(""),
		CommitBody:            ui.NewSignal(""),
		CommitAmend:           ui.NewSignal(false),
		Commits:               commits,
		MaxGraphLane:          maxLane,
		FixupCommitCount:      fixupCount,
		HistoryStart:          ui.NewSignal(""),
		HistoryCursor:         ui.NewSignal(""),
		HistoryHasMore:        ui.NewSignal(false),
		HistoryLoadingMore:    ui.NewSignal(false),
		SelectedCommit:        ui.NewSignal(""),
		LocateCommitSHA:       ui.NewSignal(""),
		LocateCommitSeq:       ui.NewSignal[uint64](0),
		CommitDetails:         ui.NewSignal[*domain.CommitDetails](nil),
		CommitHeaderExpanded:  ui.NewSignal(false),
		SelectedCommitFile:    ui.NewSignal(""),
		Inspection:            ui.NewSignal[*HistoryInspection](nil),
		SearchPath:            ui.NewSignal(""),
		SearchQuery:           ui.NewSignal(""),
		SearchAuthor:          ui.NewSignal(""),
		HistorySearchOpen:     ui.NewSignal(false),
		HistorySearchResults:  ui.NewSignalFunc([]domain.CommitSummary(nil), nil),
		HistorySearchMatched:  ui.NewSignalFunc(map[string]bool(nil), nil),
		HistorySearchScanned:  ui.NewSignal(0),
		HistorySearchCursor:   ui.NewSignal(""),
		HistorySearchHasMore:  ui.NewSignal(false),
		HistorySearchRunning:  ui.NewSignal(false),
		Branches:              ui.NewSignalFunc([]domain.BranchInfo(nil), nil),
		SelectedBranchName:    ui.NewSignal(""),
		BranchesSectionOpen:   ui.NewSignal(true),
		LocalBranchesOpen:     ui.NewSignal(true),
		RemoteBranchesOpen:    ui.NewSignal(false),
		TagsSectionOpen:       ui.NewSignal(false),
		StashesSectionOpen:    ui.NewSignal(false),
		WorktreesSectionOpen:  ui.NewSignal(false),
		SubmodulesSectionOpen: ui.NewSignal(false),
		RemotesSectionOpen:    ui.NewSignal(false),
		Tags:                  ui.NewSignalFunc([]gitcli.TagInfo(nil), nil),
		Stashes:               ui.NewSignalFunc([]domain.StashEntry(nil), nil),
		Remotes:               ui.NewSignalFunc([]gitcli.RemoteInfo(nil), nil),
		Worktrees:             ui.NewSignalFunc([]domain.WorktreeInfo(nil), nil),
		Submodules:            ui.NewSignalFunc([]gitcli.SubmoduleInfo(nil), nil),
		RepoOpState:           ui.NewSignal(app.RepoStateClean),
		Conflicts:             ui.NewSignalFunc([]gitcli.ConflictFile(nil), nil),
		ConflictPath:          ui.NewSignal(""),
		ConflictSide:          ui.NewSignal[*gitcli.ConflictSides](nil),
		BlamePath:             ui.NewSignal(""),
		BlameLines:            ui.NewSignalFunc([]domain.BlameLine(nil), nil),
		Refreshing:            ui.NewSignal(false),
		SyncRunning:           ui.NewSignal(false),
		SyncOp:                ui.NewSignal(SyncOpNone),
		SyncStage:             ui.NewSignal(""),
	}
}

// requestRefresh coalesces all requests during a running refresh into one follow-up.
func (r *RepoUIState) requestRefresh() bool {
	if r.Refreshing.Peek() {
		r.refreshPending = true
		return false
	}
	r.Refreshing.Set(true)
	return true
}

func (r *RepoUIState) finishRefresh() bool {
	pending := r.refreshPending
	r.refreshPending = false
	r.Refreshing.Set(false)
	return pending
}

// ChangeCount returns total staged + unstaged + conflicted files in the working copy.
func (r *RepoUIState) ChangeCount() int {
	wc := r.WorkingCopy.Get()
	c := len(r.Conflicts.Get())
	return len(wc.Files) + c
}

// AskpassRequest represents an active GIT_ASKPASS prompt awaiting user input.
type AskpassRequest struct {
	Prompt     string
	IsSecret   bool
	RemoteName string
	Secret     *ui.Signal[string]
	Reply      chan askpassReply
}

type askpassReply struct {
	Value string
	Err   error
}

// AIPreviewSession holds state for the interactive AI preview-before-send modal.
type AIPreviewSession struct {
	Payload    app.AIPreviewPayload
	Workspace  string
	Repo       string
	UserDraft  *ui.Signal[string]
	Response   *ui.Signal[string]
	Streaming  *ui.Signal[bool]
	Done       *ui.Signal[bool]
	SendError  *ui.Signal[string]
	ApplyTitle string
	OnApply    func(text string)
}

// ConfirmRequest holds state for generic confirmation AlertDialogs.
type ConfirmRequest struct {
	Title       string
	Message     string
	ConfirmText string
	Destructive bool
	OnConfirm   func()
}

// RebaseSession holds state for an Interactive Rebase plan modal.
type RebaseSession struct {
	WorkspaceID string
	RepoID      string
	UpstreamSHA string
	Autosquash  *ui.Signal[bool]
	OrigItems   []gitcli.InteractiveRebaseTodo
	Items       *ui.Signal[[]gitcli.InteractiveRebaseTodo]
	Running     *ui.Signal[bool]
	HasPushed   bool
	DirtyCount  int
}

// DirtyRepoInfo summarizes an uncommitted repository shown in QuitGuard.
type DirtyRepoInfo struct {
	RepoID    string
	Name      string
	Path      string
	FileCount int
}

// StashDetailState holds data for the full-viewport Stash Detail modal.
type StashDetailState struct {
	Entry domain.StashEntry
	Diffs []domain.FileDiff
}

// AppState is the central reactive view-model shared across the GitWave UI.
type AppState struct {
	Ctx    *app.AppContext
	Locale *i18n.Catalog
	Theme  *theme.Store
	Layout *LayoutState

	Workspaces      *ui.Signal[[]domain.WorkspaceSummary]
	ActiveWorkspace *ui.Signal[*domain.Workspace]
	ActiveRepoID    *ui.Signal[string]
	RepoChanges     *ui.Signal[map[string]app.RepoChanges]

	ActiveDialog      *ui.Signal[DialogKind]
	DialogOpenBool    *ui.Signal[bool]
	GitBusy           *ui.Signal[bool]
	GitCheckError     *ui.Signal[string]
	StatusText        *ui.Signal[string]
	ErrorBanner       *ui.Signal[string]
	ResourceUsage     *ui.Signal[sysmon.Snapshot]
	ShowResources     *ui.Signal[bool]
	CommandPalette    *ui.Signal[bool]
	SidebarRepoFilter *ui.Signal[string]

	DetectedTerminals *ui.Signal[[]exttools.ToolInfo]
	DetectedEditors   *ui.Signal[[]exttools.ToolInfo]
	PreferredTerminal *ui.Signal[string]
	PreferredEditor   *ui.Signal[string]

	AutoUpdateEnabled      *ui.Signal[bool]
	AutoRefreshEnabled     *ui.Signal[bool]
	AutoRefreshIntervalSec *ui.Signal[int]
	OnAutoRefreshChanged   func(enabled bool, intervalSec int)
	OnCheckForUpdates      func()
	OnAutoUpdateChanged    func(enabled bool)

	AskpassPrompt     *ui.Signal[*AskpassRequest]
	AIPreview         *ui.Signal[*AIPreviewSession]
	Confirm           *ui.Signal[*ConfirmRequest]
	RebasePlan        *ui.Signal[*RebaseSession]
	DirtyOnQuit       *ui.Signal[[]DirtyRepoInfo]
	RelinkTarget      *ui.Signal[*domain.RepoRef]
	EditRepoTarget    *ui.Signal[*domain.RepoRef]
	IgnoreFileTarget  *ui.Signal[string]
	ResetCommitTarget *ui.Signal[string]
	StashDetail       *ui.Signal[*StashDetailState]
	PRBaseBranch      *ui.Signal[string]
	PRHeadBranch      *ui.Signal[string]
	SettingsTab       *ui.Signal[int]

	Shortcuts *ui.Signal[[4]string]

	uiMu   sync.RWMutex
	win    *mygo.Window
	postFn func(func())

	repoMu     sync.Mutex
	repoStates map[string]*RepoUIState

	genMu   sync.Mutex
	nextGen uint64
	gens    map[string]uint64
	cancels map[string]context.CancelFunc

	mutMu      sync.Mutex
	mutTail    map[string]chan struct{}
	mutPending map[string]int

	// repoSelectMu serializes SelectRepo persistence so an older switch cannot
	// write the active repository after a newer selection has been assigned.
	repoSelectMu sync.Mutex
}

// NewAppState creates the root AppState backed by ctx, locale catalog, and theme store.
func NewAppState(ctx *app.AppContext, locale *i18n.Catalog, th *theme.Store) *AppState {
	if locale == nil {
		locale = i18n.NewCatalog("en")
	}
	if th == nil {
		th = theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12)
	}
	return &AppState{
		Ctx:                    ctx,
		Locale:                 locale,
		Theme:                  th,
		Layout:                 NewLayoutState(),
		Workspaces:             ui.NewSignalFunc([]domain.WorkspaceSummary(nil), nil),
		ActiveWorkspace:        ui.NewSignal[*domain.Workspace](nil),
		ActiveRepoID:           ui.NewSignal(""),
		RepoChanges:            ui.NewSignalFunc(map[string]app.RepoChanges{}, nil),
		ActiveDialog:           ui.NewSignal(DialogNone),
		DialogOpenBool:         ui.NewSignal(false),
		GitBusy:                ui.NewSignal(false),
		GitCheckError:          ui.NewSignal(""),
		StatusText:             ui.NewSignal(""),
		ErrorBanner:            ui.NewSignal(""),
		ResourceUsage:          ui.NewSignal(sysmon.Snapshot{}),
		ShowResources:          ui.NewSignal(false),
		CommandPalette:         ui.NewSignal(false),
		SidebarRepoFilter:      ui.NewSignal(""),
		DetectedTerminals:      ui.NewSignalFunc([]exttools.ToolInfo(nil), nil),
		DetectedEditors:        ui.NewSignalFunc([]exttools.ToolInfo(nil), nil),
		PreferredTerminal:      ui.NewSignal(""),
		PreferredEditor:        ui.NewSignal(""),
		AutoUpdateEnabled:      ui.NewSignal(true),
		AutoRefreshEnabled:     ui.NewSignal(false),
		AutoRefreshIntervalSec: ui.NewSignal(300),
		AskpassPrompt:          ui.NewSignal[*AskpassRequest](nil),
		AIPreview:              ui.NewSignal[*AIPreviewSession](nil),
		Confirm:                ui.NewSignal[*ConfirmRequest](nil),
		RebasePlan:             ui.NewSignal[*RebaseSession](nil),
		DirtyOnQuit:            ui.NewSignalFunc([]DirtyRepoInfo(nil), nil),
		RelinkTarget:           ui.NewSignal[*domain.RepoRef](nil),
		EditRepoTarget:         ui.NewSignal[*domain.RepoRef](nil),
		IgnoreFileTarget:       ui.NewSignal(""),
		ResetCommitTarget:      ui.NewSignal(""),
		StashDetail:            ui.NewSignal[*StashDetailState](nil),
		PRBaseBranch:           ui.NewSignal("main"),
		PRHeadBranch:           ui.NewSignal(""),
		SettingsTab:            ui.NewSignal(0),
		Shortcuts:              ui.NewSignal(domain.DefaultShortcuts),
		repoStates:             make(map[string]*RepoUIState),
		gens:                   make(map[string]uint64),
		cancels:                make(map[string]context.CancelFunc),
		mutTail:                make(map[string]chan struct{}),
		mutPending:             make(map[string]int),
	}
}

// BindUI attaches a MyGo UI context and optional window so background tasks can Post to the UI thread.
func (s *AppState) BindUI(c *ui.Context, win *mygo.Window) {
	s.uiMu.Lock()
	if c != nil {
		s.postFn = c.Post
	}
	if win != nil {
		s.win = win
	}
	s.uiMu.Unlock()
}

// Window returns the attached MyGo main window, or nil in headless mode.
func (s *AppState) Window() *mygo.Window {
	s.uiMu.RLock()
	w := s.win
	s.uiMu.RUnlock()
	return w
}

// SetPostFunc overrides the UI-thread dispatch callback (useful in non-window unit tests).
func (s *AppState) SetPostFunc(fn func(func())) {
	s.uiMu.Lock()
	s.postFn = fn
	s.uiMu.Unlock()
}

// Post dispatches fn onto the UI thread (or invokes it inline if no UI post hook is attached).
func (s *AppState) Post(fn func()) {
	if fn == nil {
		return
	}
	s.uiMu.RLock()
	post := s.postFn
	s.uiMu.RUnlock()
	if post != nil {
		post(fn)
		return
	}
	fn()
}

// RepoState returns (creating on first access) the isolated UI state for repoID.
func (s *AppState) RepoState(repoID string) *RepoUIState {
	s.repoMu.Lock()
	defer s.repoMu.Unlock()
	st, ok := s.repoStates[repoID]
	if !ok {
		st = NewRepoUIState(repoID)
		s.repoStates[repoID] = st
	}
	return st
}

// ActiveRepo returns the active domain.RepoRef or nil when none is selected.
func (s *AppState) ActiveRepo() *domain.RepoRef {
	ws := s.ActiveWorkspace.Peek()
	id := s.ActiveRepoID.Peek()
	if ws == nil || id == "" {
		return nil
	}
	for i := range ws.Repos {
		if ws.Repos[i].ID == id {
			r := ws.Repos[i]
			return &r
		}
	}
	return nil
}

// ActiveRepoReactive reads ActiveWorkspace and ActiveRepoID reactively inside bindings.
func (s *AppState) ActiveRepoReactive() *domain.RepoRef {
	ws := s.ActiveWorkspace.Get()
	id := s.ActiveRepoID.Get()
	if ws == nil || id == "" {
		return nil
	}
	for i := range ws.Repos {
		if ws.Repos[i].ID == id {
			r := ws.Repos[i]
			return &r
		}
	}
	return nil
}

// OpenDialog activates a modal dialog kind.
func (s *AppState) OpenDialog(kind DialogKind) {
	s.ActiveDialog.Set(kind)
	s.DialogOpenBool.Set(kind != DialogNone)
}

// CloseDialog dismisses the currently open modal dialog.
func (s *AppState) CloseDialog() {
	s.ActiveDialog.Set(DialogNone)
	s.DialogOpenBool.Set(false)
}

// ShowError sets ErrorBanner and StatusText with a localized message for err.
func (s *AppState) ShowError(err error) {
	if err == nil {
		return
	}
	msg := s.Locale.TranslateError(err)
	s.ErrorBanner.Set(msg)
	s.StatusText.Set(msg)
}

// ClearError clears ErrorBanner.
func (s *AppState) ClearError() {
	s.ErrorBanner.Set("")
}

// OpenConfirm opens a confirmation dialog.
func (s *AppState) OpenConfirm(title, message, confirmText string, destructive bool, onConfirm func()) {
	s.Confirm.Set(&ConfirmRequest{
		Title:       title,
		Message:     message,
		ConfirmText: confirmText,
		Destructive: destructive,
		OnConfirm:   onConfirm,
	})
	s.OpenDialog(DialogConfirm)
}

// NextGeneration increments and returns the generation counter for key.
func (s *AppState) NextGeneration(key string) uint64 {
	s.genMu.Lock()
	defer s.genMu.Unlock()
	s.nextGen++
	s.gens[key] = s.nextGen
	return s.nextGen
}

// IsCurrentGeneration checks whether gen still matches the latest generation for key.
func (s *AppState) IsCurrentGeneration(key string, gen uint64) bool {
	s.genMu.Lock()
	defer s.genMu.Unlock()
	current, ok := s.gens[key]
	return ok && current == gen
}

// startGeneration increments generation for key, cancels any in-flight task with the same key,
// and registers cancel for the new generation.
func (s *AppState) startGeneration(key string, cancel context.CancelFunc) uint64 {
	s.genMu.Lock()
	s.nextGen++
	gen := s.nextGen
	s.gens[key] = gen
	if prev := s.cancels[key]; prev != nil {
		prev()
	}
	if cancel != nil {
		s.cancels[key] = cancel
	} else {
		delete(s.cancels, key)
	}
	s.genMu.Unlock()
	return gen
}

func (s *AppState) clearCancel(key string, gen uint64) {
	s.genMu.Lock()
	if s.gens[key] == gen {
		delete(s.cancels, key)
		delete(s.gens, key)
	}
	s.genMu.Unlock()
}

// CancelTask cancels any in-flight RunTask sharing key and advances its generation
// so any late completion callback is discarded.
func (s *AppState) CancelTask(key string) {
	gen := s.startGeneration(key, nil)
	s.clearCancel(key, gen)
}

// RunTask executes work asynchronously in a background goroutine, cancelling any in-flight
// task sharing the same key, ignoring stale completions, and delivering apply on the UI thread.
func RunTask[T any](
	s *AppState,
	key string,
	work func(context.Context) (T, error),
	apply func(T, error),
) {
	ctx, cancel := context.WithTimeout(s.Ctx.Lifetime(), 2*time.Minute)
	gen := s.startGeneration(key, cancel)
	go func() {
		defer cancel()
		val, err := work(ctx)
		if s.Ctx.Lifetime().Err() != nil {
			s.clearCancel(key, gen)
			return
		}
		s.Post(func() {
			defer s.clearCancel(key, gen)
			if s.Ctx.Lifetime().Err() != nil || !s.IsCurrentGeneration(key, gen) {
				return
			}
			if apply != nil {
				apply(val, err)
			}
		})
	}()
}

func (s *AppState) enqueueMutation(scopeKey string) (<-chan struct{}, chan struct{}) {
	s.mutMu.Lock()
	defer s.mutMu.Unlock()
	if s.mutTail == nil {
		s.mutTail = make(map[string]chan struct{})
	}
	if s.mutPending == nil {
		s.mutPending = make(map[string]int)
	}
	prev := s.mutTail[scopeKey]
	done := make(chan struct{})
	s.mutTail[scopeKey] = done
	s.mutPending[scopeKey]++
	return prev, done
}

func (s *AppState) finishMutationQueue(scopeKey string, done chan struct{}) {
	s.mutMu.Lock()
	if s.mutTail[scopeKey] == done {
		delete(s.mutTail, scopeKey)
	}
	s.mutMu.Unlock()
	close(done)
}

func (s *AppState) decPendingMutation(scopeKey string) {
	s.mutMu.Lock()
	if s.mutPending != nil {
		if n := s.mutPending[scopeKey] - 1; n <= 0 {
			delete(s.mutPending, scopeKey)
		} else {
			s.mutPending[scopeKey] = n
		}
	}
	s.mutMu.Unlock()
}

// PendingMutations returns the number of queued, in-flight, or awaiting-apply mutations for scopeKey.
func (s *AppState) PendingMutations(scopeKey string) int {
	if s == nil {
		return 0
	}
	s.mutMu.Lock()
	n := s.mutPending[scopeKey]
	s.mutMu.Unlock()
	return n
}

// RunMutation executes repository write work sequentially in FIFO order per scopeKey without
// canceling earlier in-flight mutations, delivering apply on the UI thread unless the app shuts down.
func RunMutation[T any](
	s *AppState,
	scopeKey string,
	work func(context.Context) (T, error),
	apply func(T, error),
) {
	if s == nil || work == nil {
		return
	}
	lifetime := s.Ctx.Lifetime()
	if lifetime.Err() != nil {
		return
	}
	prev, done := s.enqueueMutation(scopeKey)
	go func() {
		posted := false
		defer s.finishMutationQueue(scopeKey, done)
		defer func() {
			if !posted {
				s.decPendingMutation(scopeKey)
			}
		}()
		if prev != nil {
			select {
			case <-prev:
			case <-lifetime.Done():
				return
			}
		}
		if lifetime.Err() != nil {
			return
		}
		ctx, cancel := context.WithTimeout(lifetime, 2*time.Minute)
		val, err := func() (T, error) {
			defer cancel()
			return work(ctx)
		}()
		if lifetime.Err() != nil {
			return
		}
		posted = true
		s.Post(func() {
			defer s.decPendingMutation(scopeKey)
			if lifetime.Err() != nil {
				return
			}
			if apply != nil {
				apply(val, err)
			}
		})
	}()
}

// DebounceLayoutSave schedules saving current LayoutState ratios after 300ms idle.
func (s *AppState) DebounceLayoutSave() {
	if s.Ctx == nil {
		return
	}
	s.Layout.saveMu.Lock()
	if s.Layout.saveTimer != nil {
		s.Layout.saveTimer()
		s.Layout.saveTimer = nil
	}
	ratios := s.Layout.ToRatios()
	s.Layout.saveGeneration++
	generation := s.Layout.saveGeneration
	t := time.AfterFunc(300*time.Millisecond, func() {
		s.Layout.saveMu.Lock()
		defer s.Layout.saveMu.Unlock()
		if generation != s.Layout.saveGeneration || s.Ctx.Lifetime().Err() != nil {
			return
		}
		if err := s.Ctx.SaveLayoutRatios(s.Ctx.Lifetime(), ratios); err != nil {
			s.Post(func() {
				if s.Ctx.Lifetime().Err() == nil {
					s.ShowError(err)
				}
			})
		}
	})
	s.Layout.saveTimer = func() { t.Stop() }
	s.Layout.saveMu.Unlock()
}

// SavePreference persists a UI preference and makes a storage failure visible.
func (s *AppState) SavePreference(key string, value any) {
	s.ShowError(s.Ctx.SavePreference(s.Ctx.Lifetime(), key, value))
}
