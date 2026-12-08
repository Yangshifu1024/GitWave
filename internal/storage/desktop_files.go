package storage

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"time"
	"unicode"
)

// PreparePrivateDatabase ensures a profile's SQLite database and sidecars never alias protected profiles.
func PreparePrivateDatabase(database string, protectedDirectory string, protectedDatabases []string) error {
	directory := filepath.Dir(database)
	if directory == "" || directory == "." && !strings.ContainsRune(database, filepath.Separator) {
		return fmt.Errorf("locate private database directory")
	}
	if protectedDirectory != "" && directory == protectedDirectory {
		return fmt.Errorf("the private directory refers to another GitWave profile")
	}
	if err := checkPrivateDirectory(directory, protectedDirectory); err != nil {
		return err
	}
	if err := os.MkdirAll(directory, 0o755); err != nil {
		return err
	}
	dirInfo, err := os.Lstat(directory)
	if err != nil {
		return err
	}
	if !dirInfo.IsDir() {
		return fmt.Errorf("the private database directory must be a regular directory")
	}
	if err := checkPrivateDirectory(directory, protectedDirectory); err != nil {
		return err
	}

	var privateIDs []fileIdentity
	for _, p := range sqliteFiles(database) {
		id, _, exists, err := getFileMetadata(p, false)
		if err != nil {
			return err
		}
		if exists {
			privateIDs = append(privateIDs, id)
		}
	}
	if len(privateIDs) == 0 {
		return nil
	}

	var protectedList []string
	if protectedDirectory != "" {
		protectedList = append(protectedList, filepath.Join(protectedDirectory, "state.db"))
	}
	protectedList = append(protectedList, protectedDatabases...)

	for _, protDB := range protectedList {
		protFiles, err := protectedSQLiteFiles(protDB)
		if err != nil {
			return err
		}
		for _, p := range protFiles {
			id, _, exists, err := getFileMetadata(p, true)
			if err != nil {
				return err
			}
			if exists && containsIdentity(privateIDs, id) {
				return fmt.Errorf("a private SQLite file aliases protected data")
			}
		}
	}
	return nil
}

// WorkspaceTransferFilename produces a cross-platform safe export filename for a Workspace.
func WorkspaceTransferFilename(name string) string {
	var b strings.Builder
	b.Grow(len(name))
	for _, ch := range name {
		if unicode.IsControl(ch) || strings.ContainsRune(`<>:"/\|?*`, ch) {
			b.WriteByte('_')
		} else {
			b.WriteRune(ch)
		}
	}
	safe := strings.TrimFunc(b.String(), func(r rune) bool {
		return r == '.' || unicode.IsSpace(r)
	})
	base := safe
	if base == "" {
		base = "workspace"
	}
	prefix := ""
	if reservedWindowsName(base) {
		prefix = "_"
	}
	return fmt.Sprintf("%s%s.gitwave-workspace.json", prefix, base)
}

func reservedWindowsName(name string) bool {
	token, _, _ := strings.Cut(name, ".")
	token = strings.ToUpper(strings.TrimRightFunc(token, unicode.IsSpace))
	switch token {
	case "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$":
		return true
	}
	var rest string
	switch {
	case strings.HasPrefix(token, "COM"):
		rest = strings.TrimPrefix(token, "COM")
	case strings.HasPrefix(token, "LPT"):
		rest = strings.TrimPrefix(token, "LPT")
	default:
		return false
	}
	return slices.Contains([]string{"1", "2", "3", "4", "5", "6", "7", "8", "9", "¹", "²", "³"}, rest)
}

type destinationRevision struct {
	identity fileIdentity
	size     int64
	modified time.Time
}

// WorkspaceExport represents an inspected export destination ready for atomic publication.
type WorkspaceExport struct {
	source      string
	destination string
	protected   []string
	revision    *destinationRevision
}

// PrepareWorkspaceExport validates an export path and snapshots its current revision.
func PrepareWorkspaceExport(path string, protected []string) (*WorkspaceExport, error) {
	if runtime.GOOS == "windows" {
		base := filepath.Base(path)
		if base == "." || base == string(filepath.Separator) || base == "" {
			return nil, fmt.Errorf("choose a file path")
		}
		if strings.ContainsRune(base, ':') || reservedWindowsName(base) {
			return nil, fmt.Errorf("choose an ordinary file name")
		}
	}
	source, err := filepath.Abs(path)
	if err != nil {
		return nil, err
	}
	dest, rev, err := checkWorkspaceExportDestination(source, protected)
	if err != nil {
		return nil, err
	}
	copiedProtected := make([]string, len(protected))
	copy(copiedProtected, protected)
	return &WorkspaceExport{
		source:      source,
		destination: dest,
		protected:   copiedProtected,
		revision:    rev,
	}, nil
}

// Destination returns the canonicalized export file path.
func (e *WorkspaceExport) Destination() string {
	return e.destination
}

// ReplacesFile reports whether the destination already existed when prepared.
func (e *WorkspaceExport) ReplacesFile() bool {
	return e.revision != nil
}

// Publish atomically writes payload to the destination if it still matches the inspected state.
func (e *WorkspaceExport) Publish(payload string) error {
	parent := filepath.Dir(e.destination)
	tmp, err := os.CreateTemp(parent, ".gitwave-export-*")
	if err != nil {
		return err
	}
	tmpPath := tmp.Name()
	cleanupTmp := true
	defer func() {
		if cleanupTmp {
			_ = os.Remove(tmpPath)
		}
	}()

	if _, err := tmp.WriteString(payload); err != nil {
		_ = tmp.Close()
		return err
	}
	if err := tmp.Sync(); err != nil {
		_ = tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}

	dest, rev, err := checkWorkspaceExportDestination(e.source, e.protected)
	if err != nil {
		return err
	}
	if dest != e.destination || !revisionsEqual(rev, e.revision) {
		return fmt.Errorf("the export destination changed; review the path and try again")
	}

	if e.ReplacesFile() {
		if err := os.Rename(tmpPath, dest); err != nil {
			return err
		}
		cleanupTmp = false
		return nil
	}

	// Non-clobber atomic publish: link fails with EEXIST if dest appeared concurrently.
	if err := os.Link(tmpPath, dest); err == nil {
		_ = os.Remove(tmpPath)
		cleanupTmp = false
		return nil
	} else if errors.Is(err, os.ErrExist) {
		return err
	}

	// Fallback for filesystems without hardlink support.
	if _, statErr := os.Lstat(dest); statErr == nil {
		return os.ErrExist
	} else if !os.IsNotExist(statErr) {
		return statErr
	}
	if err := os.Rename(tmpPath, dest); err != nil {
		return err
	}
	cleanupTmp = false
	return nil
}

func checkWorkspaceExportDestination(path string, databases []string) (string, *destinationRevision, error) {
	dest, err := withCanonicalParent(path)
	if err != nil {
		return "", nil, err
	}
	outputDir := filepath.Dir(dest)
	outputName := filepath.Base(dest)

	var rev *destinationRevision
	id, info, exists, err := getFileMetadata(dest, false)
	if err != nil {
		return "", nil, err
	}
	if exists {
		if info.Mode()&0o200 == 0 {
			return "", nil, fmt.Errorf("the export file is read-only")
		}
		rev = &destinationRevision{
			identity: id,
			size:     info.Size(),
			modified: info.ModTime(),
		}
	}

	outputDirInfo, outputDirErr := os.Stat(outputDir)
	for _, dbPath := range databases {
		protFiles, err := protectedSQLiteFiles(dbPath)
		if err != nil {
			return "", nil, err
		}
		for _, prot := range protFiles {
			canon, err := withCanonicalParent(prot)
			if err != nil {
				if os.IsNotExist(err) {
					continue
				}
				return "", nil, err
			}
			protName := filepath.Base(canon)
			protDir := filepath.Dir(canon)
			sameDir := protDir == outputDir
			if !sameDir && outputDirErr == nil {
				if protDirInfo, err := os.Stat(protDir); err == nil && os.SameFile(protDirInfo, outputDirInfo) {
					sameDir = true
				}
			}
			if strings.EqualFold(protName, outputName) && sameDir {
				return "", nil, fmt.Errorf("the export path is reserved for GitWave data")
			}
			if rev != nil {
				protID, _, protExists, err := getFileMetadata(canon, true)
				if err != nil {
					return "", nil, err
				}
				if protExists && equalFileIdentity(protID, rev.identity) {
					return "", nil, fmt.Errorf("the export path refers to a GitWave database or SQLite sidecar")
				}
			}
		}
	}
	return dest, rev, nil
}

func withCanonicalParent(path string) (string, error) {
	abs, err := filepath.Abs(path)
	if err != nil {
		return "", err
	}
	file := filepath.Base(abs)
	parent := filepath.Dir(abs)
	canonParent, err := filepath.EvalSymlinks(parent)
	if err != nil {
		return "", err
	}
	return filepath.Join(canonParent, file), nil
}

func checkPrivateDirectory(directory string, protected string) error {
	if protected == "" {
		return nil
	}
	canonProtected, err := filepath.EvalSymlinks(protected)
	if err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	protInfo, protStatErr := os.Stat(canonProtected)

	cur := directory
	for cur != "" {
		existing, err := filepath.EvalSymlinks(cur)
		if err == nil {
			if existing == canonProtected || strings.HasPrefix(existing, canonProtected+string(filepath.Separator)) {
				return fmt.Errorf("the private directory refers to another GitWave profile")
			}
			if protStatErr == nil {
				if exInfo, exErr := os.Stat(existing); exErr == nil && os.SameFile(exInfo, protInfo) {
					return fmt.Errorf("the private directory refers to another GitWave profile")
				}
			}
			break
		}
		if !os.IsNotExist(err) {
			return err
		}
		parent := filepath.Dir(cur)
		if parent == cur {
			break
		}
		cur = parent
	}
	return nil
}

func sqliteFiles(database string) [4]string {
	return [4]string{
		database,
		database + "-wal",
		database + "-shm",
		database + "-journal",
	}
}

func protectedSQLiteFiles(database string) ([]string, error) {
	files := sqliteFiles(database)
	out := make([]string, 0, 8)
	out = append(out, files[:]...)
	canon, err := filepath.EvalSymlinks(database)
	if err == nil && canon != database {
		canonFiles := sqliteFiles(canon)
		out = append(out, canonFiles[:]...)
	} else if err != nil && !os.IsNotExist(err) {
		return nil, err
	}
	return out, nil
}

func containsIdentity(list []fileIdentity, target fileIdentity) bool {
	for _, item := range list {
		if equalFileIdentity(item, target) {
			return true
		}
	}
	return false
}

func revisionsEqual(a, b *destinationRevision) bool {
	if a == nil || b == nil {
		return a == nil && b == nil
	}
	return equalFileIdentity(a.identity, b.identity) &&
		a.size == b.size &&
		a.modified.Equal(b.modified)
}
