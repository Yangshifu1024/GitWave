package oscommands

import (
	"errors"
	"strings"
	"testing"
)

func TestResolveWindowsExePATHEXT(t *testing.T) {
	exts := windowsPathExt("")
	if strings.Join(exts, ",") != ".com,.exe,.bat,.cmd" {
		t.Fatalf("default PATHEXT = %v", exts)
	}

	got, ok := resolveWindowsExe(`git.exe`, `C:\src`, []string{".com", ".exe"}, func(string) bool {
		t.Fatal("recognized extension must not search further")
		return true
	})
	if !ok || got != `C:\src\git.exe` {
		t.Fatalf("recognized extension: got %q ok=%v", got, ok)
	}
	got, ok = resolveWindowsExe(`C:\foo\example.com`, ``, []string{".com", ".exe"}, func(string) bool {
		t.Fatal("example.com must not be rewritten")
		return true
	})
	if !ok || got != `C:\foo\example.com` {
		t.Fatalf("example.com: got %q ok=%v", got, ok)
	}

	var lookups []string
	got, ok = resolveWindowsExe(`git`, `C:\src`, []string{".com", ".exe"}, func(p string) bool {
		lookups = append(lookups, p)
		return p == `C:\src\git.exe`
	})
	if !ok || got != `C:\src\git.exe` {
		t.Fatalf("relative git.exe: got %q ok=%v lookups=%v", got, ok, lookups)
	}
	if strings.Join(lookups, "|") != `C:\src\git.com|C:\src\git.exe` {
		t.Fatalf("lookups = %v", lookups)
	}

	got, ok = resolveWindowsExe(`git`, `C:\src`, []string{".com", ".exe"}, func(p string) bool {
		return p == `C:\src\git.com` || p == `C:\src\git.exe`
	})
	if !ok || got != `C:\src\git.com` {
		t.Fatalf(".com should win: got %q ok=%v", got, ok)
	}

	got, ok = resolveWindowsExe(`tool.txt`, `C:\work`, []string{".exe"}, func(p string) bool {
		return p == `C:\work\tool.txt.exe`
	})
	if !ok || got != `C:\work\tool.txt.exe` {
		t.Fatalf("non-PATHEXT extension: got %q ok=%v", got, ok)
	}

	got, ok = resolveWindowsExe(`C:\bin\tool`, `D:\other`, []string{".exe"}, func(p string) bool {
		return p == `C:\bin\tool.exe`
	})
	if !ok || got != `C:\bin\tool.exe` {
		t.Fatalf("drive-absolute: got %q ok=%v", got, ok)
	}

	got, ok = resolveWindowsExe(`\\server\share\git`, `C:\work`, []string{".exe"}, func(p string) bool {
		return p == `\\server\share\git.exe`
	})
	if !ok || got != `\\server\share\git.exe` {
		t.Fatalf("UNC: got %q ok=%v", got, ok)
	}

	got, ok = resolveWindowsExe(`C:git`, `C:\repo`, []string{".exe"}, func(p string) bool {
		return p == `C:\repo\git.exe`
	})
	if !ok || got != `C:\repo\git.exe` {
		t.Fatalf("same-drive C:git: got %q ok=%v", got, ok)
	}
	got, ok = resolveWindowsExe(`C:git`, `D:\repo`, []string{".exe"}, func(p string) bool {
		if strings.HasPrefix(p, `D:`) {
			t.Fatalf("other drive joined C:git to %s", p)
		}
		return p == `C:git.exe`
	})
	if !ok || got != `C:git.exe` {
		t.Fatalf("other-drive C:git: got %q ok=%v", got, ok)
	}
	got, ok = resolveWindowsExe(`\git`, `D:\repo`, []string{".exe"}, func(p string) bool {
		return p == `D:\git.exe`
	})
	if !ok || got != `D:\git.exe` {
		t.Fatalf("root-relative: got %q ok=%v", got, ok)
	}
}

func TestPrepareWindowsEnv(t *testing.T) {
	got, err := prepareWindowsEnv([]string{
		`=C:=C:\windows`,
		`Path=first`,
		`=D:=D:\data`,
		`PATH=second`,
		"plain",
		"",
	}, `C:\Windows`)
	if err != nil {
		t.Fatal(err)
	}
	want := []string{
		`=C:=C:\windows`,
		`=D:=D:\data`,
		"plain",
		`PATH=second`,
		`SYSTEMROOT=C:\Windows`,
	}
	if strings.Join(got, "\n") != strings.Join(want, "\n") {
		t.Fatalf("env =\n%s\nwant\n%s", strings.Join(got, "\n"), strings.Join(want, "\n"))
	}

	got, err = prepareWindowsEnv([]string{"b=1", "plain", "A=Ü", "name=café"}, `C:\Windows`)
	if err != nil {
		t.Fatal(err)
	}
	wantSpell := []string{"plain", "A=Ü", "b=1", "name=café", `SYSTEMROOT=C:\Windows`}
	if strings.Join(got, "\n") != strings.Join(wantSpell, "\n") {
		t.Fatalf("sorted spelling =\n%s\nwant\n%s", strings.Join(got, "\n"), strings.Join(wantSpell, "\n"))
	}

	got, err = prepareWindowsEnv([]string{`SystemRoot=D:\Win`}, `C:\Windows`)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 1 || got[0] != `SystemRoot=D:\Win` {
		t.Fatalf("existing SYSTEMROOT = %v", got)
	}

	got, err = prepareWindowsEnv([]string{"OK=1", "BAD\x00=x", "OK=2"}, `C:\Windows`)
	if !errors.Is(err, errEnvNUL) {
		t.Fatalf("NUL err = %v", err)
	}
	if got != nil {
		t.Fatalf("NUL produced a partial block: %v", got)
	}
}
