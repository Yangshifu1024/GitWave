package gitcli

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"strconv"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// ListBranches returns all local and remote branches using a single `git for-each-ref` invocation.
func (c *GitClient) ListBranches(ctx context.Context, repoPath string) ([]domain.BranchInfo, error) {
	format := "%(refname)%00%(refname:short)%00%(objectname)%00%(HEAD)%00%(upstream:short)%00%(upstream:track,nobracket)%00%(committerdate:unix)%01"
	res, err := c.RunRead(ctx, repoPath, "for-each-ref", "--format="+format, "refs/heads", "refs/remotes")
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("for-each-ref", res, err)
	}

	branches := []domain.BranchInfo{}
	records := bytes.Split(res.Stdout, []byte{1})
	for _, rec := range records {
		rec = bytes.TrimLeft(rec, "\r\n")
		if len(rec) == 0 {
			continue
		}
		fields := strings.Split(string(rec), "\x00")
		if len(fields) < 7 {
			continue
		}
		fullRef := fields[0]
		shortName := fields[1]
		sha := fields[2]
		headMark := fields[3]
		upstreamShort := fields[4]
		track := fields[5]
		timeStr := strings.TrimSpace(fields[6])

		if strings.HasPrefix(fullRef, "refs/remotes/") && strings.HasSuffix(fullRef, "/HEAD") {
			continue
		}

		kind := domain.BranchKindLocal
		if strings.HasPrefix(fullRef, "refs/remotes/") {
			kind = domain.BranchKindRemote
		}

		var upstreamPtr *string
		if kind == domain.BranchKindLocal && upstreamShort != "" {
			u := upstreamShort
			upstreamPtr = &u
		}

		ahead, behind := parseTrackAheadBehind(track)
		commitTime, _ := strconv.ParseInt(timeStr, 10, 64)

		branches = append(branches, domain.BranchInfo{
			Name:           shortName,
			Kind:           kind,
			IsCurrent:      headMark == "*",
			Upstream:       upstreamPtr,
			Ahead:          ahead,
			Behind:         behind,
			LastCommitSHA:  sha,
			LastCommitTime: commitTime,
		})
	}
	return branches, nil
}

func parseTrackAheadBehind(track string) (ahead, behind uint32) {
	if track == "" {
		return 0, 0
	}
	for _, part := range strings.Split(track, ",") {
		part = strings.TrimSpace(part)
		if strings.HasPrefix(part, "ahead ") {
			if v, err := strconv.ParseUint(strings.TrimPrefix(part, "ahead "), 10, 32); err == nil {
				ahead = uint32(v)
			}
		} else if strings.HasPrefix(part, "behind ") {
			if v, err := strconv.ParseUint(strings.TrimPrefix(part, "behind "), 10, 32); err == nil {
				behind = uint32(v)
			}
		}
	}
	return ahead, behind
}

// CreateBranch creates a branch pointing at fromSHA (or HEAD if empty).
func (c *GitClient) CreateBranch(ctx context.Context, repoPath, name, fromSHA string, force bool) error {
	if strings.TrimSpace(name) == "" {
		return domain.NewProtocolError(errcodes.GitBranchSelectionRequired, "branch name cannot be empty")
	}
	args := []string{"branch"}
	if force {
		args = append(args, "-f")
	}
	args = append(args, name)
	if fromSHA != "" {
		args = append(args, fromSHA)
	}
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("branch", res, err)
	}
	return nil
}

// DeleteBranch deletes a local branch, refusing the currently checked-out branch.
func (c *GitClient) DeleteBranch(ctx context.Context, repoPath, name string, force bool) error {
	if cur, ok := c.currentBranchName(ctx, repoPath); ok && cur == name {
		return domain.NewProtocolErrorWith(
			errcodes.GitBranchDeleteCheckedOut,
			fmt.Sprintf("cannot delete the checked-out branch: %s", name),
			domain.ErrorParam{Key: "name", Value: name},
		)
	}
	flag := "-d"
	if force {
		flag = "-D"
	}
	res, err := c.RunWrite(ctx, repoPath, "-c", "core.abbrev=no", "branch", flag, "--", name)
	if err != nil || res.ExitCode != 0 {
		classified := ClassifyGitError("branch", res, err)
		var appErr *domain.AppError
		if errors.As(classified, &appErr) && appErr.Code == errcodes.GitBranchDeleteNotMerged && !hasNonEmptyErrorParam(appErr.Params, "name") {
			return domain.NewProtocolErrorWith(
				errcodes.GitBranchDeleteNotMerged,
				appErr.Message,
				domain.ErrorParam{Key: "name", Value: name},
			).WithCause(appErr.Cause)
		}
		return classified
	}
	if action, ok := ctx.Value(undoActionKey{}).(*undoAction); ok {
		prefix := "Deleted branch " + name + " (was "
		message := strings.TrimSpace(string(res.Stdout))
		if strings.HasPrefix(message, prefix) && strings.HasSuffix(message, ").") {
			action.deletedOID = strings.TrimSuffix(strings.TrimPrefix(message, prefix), ").")
		}
	}
	return nil
}

// CheckoutBranch switches HEAD to the named local branch.
func (c *GitClient) CheckoutBranch(ctx context.Context, repoPath, name string, force bool) error {
	args := []string{"checkout"}
	if force {
		args = append(args, "-f")
	}
	args = append(args, name)
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("checkout", res, err)
	}
	return nil
}

// CheckoutRemoteBranch performs DWIM checkout for a remote-tracking branch.
func (c *GitClient) CheckoutRemoteBranch(ctx context.Context, repoPath, remoteBranch string) (domain.CheckoutRemoteOutcome, error) {
	localName := c.localNameForRemote(ctx, repoPath, remoteBranch)
	if cur, ok := c.currentBranchName(ctx, repoPath); ok && cur == localName {
		return domain.CheckoutRemoteOutcome{
			Created:        false,
			AlreadyCurrent: true,
			LocalName:      localName,
		}, nil
	}

	// Check if local branch already exists.
	existsRes, existsErr := c.RunRead(ctx, repoPath, "show-ref", "--verify", "--quiet", "refs/heads/"+localName)
	if existsErr == nil && existsRes.ExitCode == 0 {
		if err := c.CheckoutBranch(ctx, repoPath, localName, false); err != nil {
			return domain.CheckoutRemoteOutcome{}, err
		}
		return domain.CheckoutRemoteOutcome{
			Created:        false,
			AlreadyCurrent: false,
			LocalName:      localName,
		}, nil
	}

	res, err := c.RunWrite(ctx, repoPath, "checkout", "--track", "-b", localName, remoteBranch)
	if err != nil || res.ExitCode != 0 {
		return domain.CheckoutRemoteOutcome{}, ClassifyGitError("checkout", res, err)
	}
	return domain.CheckoutRemoteOutcome{
		Created:        true,
		AlreadyCurrent: false,
		LocalName:      localName,
	}, nil
}

func (c *GitClient) localNameForRemote(ctx context.Context, repoPath, remoteBranch string) string {
	remotes, err := c.ListRemotes(ctx, repoPath)
	if err == nil {
		for _, r := range remotes {
			prefix := r + "/"
			if strings.HasPrefix(remoteBranch, prefix) {
				return strings.TrimPrefix(remoteBranch, prefix)
			}
		}
	}
	if _, rest, ok := strings.Cut(remoteBranch, "/"); ok && rest != "" {
		return rest
	}
	return remoteBranch
}

// CheckoutCommit detaches HEAD at oid.
func (c *GitClient) CheckoutCommit(ctx context.Context, repoPath, oid string, force bool) error {
	args := []string{"checkout"}
	if force {
		args = append(args, "-f")
	}
	args = append(args, "--detach", oid)
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("checkout", res, err)
	}
	return nil
}

// RenameBranch renames oldName to newName.
func (c *GitClient) RenameBranch(ctx context.Context, repoPath, oldName, newName string, force bool) error {
	flag := "-m"
	if force {
		flag = "-M"
	}
	res, err := c.RunWrite(ctx, repoPath, "branch", flag, oldName, newName)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("branch", res, err)
	}
	return nil
}

// SetBranchUpstream sets or unsets the upstream tracking branch for branch.
func (c *GitClient) SetBranchUpstream(ctx context.Context, repoPath, branch string, upstream *string) error {
	var args []string
	if upstream != nil && strings.TrimSpace(*upstream) != "" {
		args = []string{"branch", "--set-upstream-to=" + *upstream, branch}
	} else {
		args = []string{"branch", "--unset-upstream", branch}
	}
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("branch", res, err)
	}
	return nil
}

// PRBaseBranch detects the likely default base branch (origin/HEAD -> main -> master).
func (c *GitClient) PRBaseBranch(ctx context.Context, repoPath string) string {
	res, err := c.RunRead(ctx, repoPath, "symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD")
	if err == nil && res.ExitCode == 0 {
		s := strings.TrimSpace(string(res.Stdout))
		if trimmed := strings.TrimPrefix(s, "origin/"); trimmed != "" {
			return trimmed
		}
	}
	for _, candidate := range []string{"main", "master"} {
		r, rErr := c.RunRead(ctx, repoPath, "show-ref", "--verify", "--quiet", "refs/heads/"+candidate)
		if rErr == nil && r.ExitCode == 0 {
			return candidate
		}
	}
	return ""
}

func (c *GitClient) currentBranchName(ctx context.Context, repoPath string) (string, bool) {
	res, err := c.RunRead(ctx, repoPath, "symbolic-ref", "-q", "--short", "HEAD")
	if err != nil || res.ExitCode != 0 {
		return "", false
	}
	name := strings.TrimSpace(string(res.Stdout))
	return name, name != ""
}

func hasNonEmptyErrorParam(params []domain.ErrorParam, key string) bool {
	for _, p := range params {
		if p.Key == key && p.Value != "" {
			return true
		}
	}
	return false
}
