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
	same := func(p string) (string, error) { return p, nil }

	phase, ok := lookWindowsExtensions(`git`, `C:\repo`, []string{".com", ".exe"}, func(p string) bool {
		return p == `C:\repo\git.com`
	})
	if !ok || phase != `git.com` {
		t.Fatalf("phase one = %q ok=%v", phase, ok)
	}
	got, ok := resolveWindowsExe(`git`, `C:\repo`, []string{".com", ".exe"}, same, func(p string) bool {
		return p == `C:\repo\git.com`
	})
	if !ok || got != `C:\repo\git.com` {
		t.Fatalf("git.com join: got %q ok=%v", got, ok)
	}

	got, ok = resolveWindowsExe(`git.exe`, `C:\repo`, []string{".com", ".exe"}, same, func(p string) bool {
		if strings.Contains(p, `git.exe.com`) {
			t.Fatalf("recognized extension searched %s", p)
		}
		return true
	})
	if !ok || got != `C:\repo\git.exe` {
		t.Fatalf("recognized extension: got %q ok=%v", got, ok)
	}

	got, ok = resolveWindowsExe(`git.exe`, `C:\repo\..\bin`, []string{".exe"}, func(p string) (string, error) {
		if p == `C:\repo\..\bin` {
			return `C:\bin`, nil
		}
		return p, nil
	}, func(string) bool {
		t.Fatal("recognized extension must not be stat'd")
		return false
	})
	if !ok || got != `C:\bin\git.exe` || strings.Contains(got, `..`) {
		t.Fatalf("normalized dir: got %q ok=%v", got, ok)
	}

	got, ok = resolveWindowsExe(`C:\foo\example.com`, ``, []string{".com", ".exe"}, same, func(string) bool {
		t.Fatal("example.com must not be rewritten")
		return true
	})
	if !ok || got != `C:\foo\example.com` {
		t.Fatalf("example.com: got %q ok=%v", got, ok)
	}

	got, ok = resolveWindowsExe(`tool.txt`, `C:\work`, []string{".exe"}, same, func(p string) bool {
		return p == `C:\work\tool.txt.exe`
	})
	if !ok || got != `C:\work\tool.txt.exe` {
		t.Fatalf("non-PATHEXT extension: got %q ok=%v", got, ok)
	}

	got, ok = resolveWindowsExe(`C:\bin\tool`, `D:\other`, []string{".exe"}, same, func(p string) bool {
		return p == `C:\bin\tool.exe`
	})
	if !ok || got != `C:\bin\tool.exe` {
		t.Fatalf("drive-absolute: got %q ok=%v", got, ok)
	}

	got, ok = resolveWindowsExe(`\\server\share\git`, `C:\work`, []string{".exe"}, same, func(p string) bool {
		return p == `\\server\share\git.exe`
	})
	if !ok || got != `\\server\share\git.exe` {
		t.Fatalf("UNC: got %q ok=%v", got, ok)
	}

	got, ok = resolveWindowsExe(`C:git`, `C:\repo`, []string{".exe"}, same, func(p string) bool {
		return p == `C:git.exe`
	})
	if !ok || got != `C:\repo\git.exe` {
		t.Fatalf("same-drive C:git: got %q ok=%v", got, ok)
	}
	got, ok = resolveWindowsExe(`C:git`, `D:\repo`, []string{".exe"}, same, func(p string) bool {
		if strings.HasPrefix(p, `D:`) {
			t.Fatalf("other drive joined C:git to %s", p)
		}
		return p == `C:git.exe`
	})
	if !ok || got != `C:git.exe` {
		t.Fatalf("other-drive C:git: got %q ok=%v", got, ok)
	}
	got, ok = resolveWindowsExe(`\git`, `D:\repo`, []string{".exe"}, same, func(p string) bool {
		return p == `\git.exe`
	})
	if !ok || got != `D:\git.exe` {
		t.Fatalf("root-relative: got %q ok=%v", got, ok)
	}

	var driveLookups []string
	_, ok = lookWindowsExtensions(`git`, `C:`, []string{".com", ".exe"}, func(p string) bool {
		driveLookups = append(driveLookups, p)
		return false
	})
	if ok {
		t.Fatal("C: git unexpectedly found")
	}
	if strings.Join(driveLookups, "|") != `C:git.com|C:git.exe` {
		t.Fatalf("drive-relative search = %v, want C:git.com|C:git.exe", driveLookups)
	}

	var uncLookups []string
	_, ok = lookWindowsExtensions(`git`, `\\server\share`, []string{".exe"}, func(p string) bool {
		uncLookups = append(uncLookups, p)
		return false
	})
	if ok {
		t.Fatal("UNC git unexpectedly found")
	}
	if strings.Join(uncLookups, "|") != `\\server\share\git.exe` {
		t.Fatalf("UNC search = %v, want \\\\server\\share\\git.exe", uncLookups)
	}

	got, ok = resolveWindowsExe(`git.exe`, `C:\repo`, []string{".exe"}, func(string) (string, error) {
		return `\\server\share`, nil
	}, func(string) bool {
		t.Fatal("UNC directory must be rejected before a search")
		return false
	})
	if ok {
		t.Fatalf("UNC directory produced %q", got)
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

	empty, err := encodeWindowsEnvBlock([]string{})
	if err != nil {
		t.Fatal(err)
	}
	if len(empty) != 2 || empty[0] != 0 || empty[1] != 0 {
		t.Fatalf("empty block = %v, want two NULs", empty)
	}

	block, err := encodeWindowsEnvBlock([]string{"\xed\xa0\x80"})
	if err != nil {
		t.Fatal(err)
	}
	if len(block) < 1 || block[0] != 0xFFFD {
		t.Fatalf("WTF-8 block = %x", block)
	}
	for _, word := range block {
		if word == 0xD800 {
			t.Fatalf("surrogate leaked: %x", block)
		}
	}
}
