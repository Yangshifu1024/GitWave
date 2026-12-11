package gitcli

import (
	"context"
	"errors"
	"strings"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

// signingAbortTimeout bounds cleanup after a signer failure so a canceled or
// timed-out operation context cannot leave rebase/merge/cherry-pick/revert open.
const signingAbortTimeout = 30 * time.Second

// SigningConfig describes Git's effective settings. Git owns signing and key access.
type SigningConfig struct {
	Enabled     bool
	Format, Key string
}

func (c *GitClient) SigningConfig(ctx context.Context, path string) (SigningConfig, error) {
	var config SigningConfig
	enabled, err := c.RunRead(ctx, path, "config", "--type=bool", "--get", "commit.gpgsign")
	if err == nil && enabled.ExitCode == 1 {
		return config, nil
	}
	if err != nil || enabled.ExitCode != 0 {
		return config, ClassifyGitError("config", enabled, err)
	}
	if strings.TrimSpace(string(enabled.Stdout)) != "true" {
		return config, nil
	}
	config.Enabled = true
	config.Format = "GPG"
	opts, err := c.RunRead(ctx, path, "config", "--null", "--get-regexp", `^(gpg\.format|user\.signingkey)$`)
	if err != nil || opts.ExitCode > 1 {
		return config, ClassifyGitError("config", opts, err)
	}
	for _, entry := range strings.Split(string(opts.Stdout), "\x00") {
		k, v, _ := strings.Cut(entry, "\n")
		switch k {
		case "gpg.format":
			if v != "openpgp" {
				config.Format = strings.ToUpper(v)
			}
		case "user.signingkey":
			config.Key = v
		}
	}
	return config, nil
}

// VerifyCommitSignature asks Git to verify just the displayed commit using the
// configured signer and trust policy. Unsigned commits have no badge.
func (c *GitClient) VerifyCommitSignature(ctx context.Context, repoPath, sha string) (*domain.CommitSignature, error) {
	res, err := c.RunRead(ctx, repoPath, "show", "-s", "--no-show-signature", "--format=%G?%x00%GS%x00%GF", "--end-of-options", sha, "--")
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("show", res, err)
	}
	fields := strings.SplitN(strings.TrimRight(string(res.Stdout), "\r\n"), "\x00", 3)
	if len(fields) != 3 {
		return nil, domain.NewProtocolErrorWith(errcodes.GitError, "Invalid signature response", domain.ErrorParam{Key: "error", Value: "Invalid signature response"})
	}
	return commitSignature(fields[0], fields[1], fields[2], res.Stderr), nil
}

func commitSignature(status, signer, fingerprint string, stderr []byte) *domain.CommitSignature {
	var state domain.SignatureStatus
	switch status {
	case "N":
		// Git also returns N for a signed SSH commit when its trust file is missing.
		if !strings.Contains(string(stderr), "gpg.ssh.allowedSignersFile") {
			return nil
		}
		state = domain.SignatureUnverified
	case "G":
		state = domain.SignatureVerified
	case "B", "X", "Y", "R":
		state = domain.SignatureInvalid
	default:
		state = domain.SignatureUnverified
	}
	return &domain.CommitSignature{Status: state, Signer: signer, Fingerprint: fingerprint}
}

func signingFailure(res oscommands.Result) error {
	detail := strings.TrimSpace(string(res.Stderr))
	msg := strings.ToLower(detail)
	signerFailed := strings.Contains(msg, "failed to sign") || strings.Contains(msg, "couldn't load public key") || strings.Contains(msg, "could not sign")
	if res.ExitCode == 0 || !signerFailed {
		return nil
	}
	reason := []rune(detail)
	if len(reason) > 1500 {
		detail = string(reason[:1500]) + "…"
	}
	return domain.NewProtocolErrorWith(errcodes.GitSigningFailed, detail, domain.ErrorParam{Key: "reason", Value: detail})
}

// rollbackSigningFailure aborts a newly started sequence if Git left it active.
// A failed manual commit of an existing conflict resolution keeps the user's index.
// Detection and abort use a detached context so an already-canceled or timed-out
// operation context cannot skip cleanup.
func (c *GitClient) rollbackSigningFailure(ctx context.Context, repoPath, op string, res oscommands.Result) error {
	cause := signingFailure(res)
	if cause == nil {
		return nil
	}
	abortCtx, cancel := context.WithTimeout(context.WithoutCancel(ctx), signingAbortTimeout)
	defer cancel()
	active := false
	switch op {
	case "rebase":
		active = c.IsRebaseInProgress(abortCtx, repoPath)
	case "merge":
		active = c.IsMergeInProgress(abortCtx, repoPath)
	case "revert":
		active = c.hasGitDirMarker(abortCtx, repoPath, "REVERT_HEAD") || c.hasGitDirMarker(abortCtx, repoPath, "sequencer/head")
	case "cherry-pick":
		active = c.hasGitDirMarker(abortCtx, repoPath, "CHERRY_PICK_HEAD")
	}
	if !active {
		return cause
	}
	undone, err := c.RunWrite(abortCtx, repoPath, op, "--abort")
	if err != nil || undone.ExitCode != 0 {
		return errors.Join(cause, ClassifyGitError(op+" --abort", undone, err))
	}
	return cause
}
