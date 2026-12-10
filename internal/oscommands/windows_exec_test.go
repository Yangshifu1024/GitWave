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

	got, ok := resolveWindowsExe(`tool.EXE`, `C:\work`, []string{".exe"}, func(p string) bool {
		return p == `C:\work\tool.EXE`
	})
	if !ok || got != `C:\work\tool.EXE` {
		t.Fatalf("known extension: got %q ok=%v", got, ok)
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

	got, err = prepareWindowsEnv([]string{"b=1", "A=2"}, `C:\Windows`)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) < 2 || got[0] != "A=2" || got[1] != "b=1" {
		t.Fatalf("sorted env = %v", got)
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
	if strings.Join(got, "|") != "OK=2|SYSTEMROOT=C:\\Windows" {
		t.Fatalf("NUL env = %v", got)
	}
}
