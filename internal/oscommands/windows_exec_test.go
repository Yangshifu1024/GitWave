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

	got, ok := resolveWindowsExe(`tool.EXE`, `C:\work`, []string{".exe"}, func(string) bool {
		t.Fatal("extension already in PATHEXT should not be stat'd")
		return false
	})
	if !ok || got != `tool.EXE` {
		t.Fatalf("known extension: got %q ok=%v", got, ok)
	}

	var lookups []string
	got, ok = resolveWindowsExe(`bin\tool`, `C:\work`, []string{".com", ".exe"}, func(p string) bool {
		lookups = append(lookups, p)
		return p == `C:\work\bin\tool.exe`
	})
	if !ok || got != `bin\tool.exe` {
		t.Fatalf("relative: got %q ok=%v lookups=%v", got, ok, lookups)
	}
	wantLookups := []string{
		`C:\work\bin\tool`,
		`C:\work\bin\tool.com`,
		`C:\work\bin\tool.exe`,
	}
	if strings.Join(lookups, "|") != strings.Join(wantLookups, "|") {
		t.Fatalf("lookups = %v, want %v", lookups, wantLookups)
	}

	got, ok = resolveWindowsExe(`C:\bin\tool`, `D:\other`, []string{".exe"}, func(p string) bool {
		return p == `C:\bin\tool.exe`
	})
	if !ok || got != `C:\bin\tool.exe` {
		t.Fatalf("absolute: got %q ok=%v", got, ok)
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
		`PATH=second`,
		"plain",
		`SYSTEMROOT=C:\Windows`,
	}
	if strings.Join(got, "\n") != strings.Join(want, "\n") {
		t.Fatalf("env =\n%s\nwant\n%s", strings.Join(got, "\n"), strings.Join(want, "\n"))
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
